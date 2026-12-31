// Apple-style Liquid Glass HLSL shaders (Shader Model 5.0).
// Compiled at startup via system d3dcompiler_47.dll (zero external runtime dependencies).

Texture2D TexSharp : register(t0);
Texture2D TexSoft  : register(t1);
Texture2D TexBlur  : register(t2);
SamplerState LinearClamp : register(s0);

struct VsOut {
    float4 pos : SV_Position;
    float2 uv  : TEXCOORD0;
};

VsOut vs_main(uint id : SV_VertexID) {
    VsOut o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.uv = uv;
    o.pos = float4(uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    return o;
}

// --- Dual-Kawase optical blur passes ---

cbuffer BlurCB : register(b0) {
    float2 texel;
    float  offset;
    float  _blur_pad;
};

float4 ps_blur_down(VsOut i) : SV_Target {
    float2 d = texel * offset;
    float4 sum = TexSharp.Sample(LinearClamp, i.uv) * 4.0;
    sum += TexSharp.Sample(LinearClamp, i.uv + float2(-d.x, -d.y));
    sum += TexSharp.Sample(LinearClamp, i.uv + float2( d.x, -d.y));
    sum += TexSharp.Sample(LinearClamp, i.uv + float2(-d.x,  d.y));
    sum += TexSharp.Sample(LinearClamp, i.uv + float2( d.x,  d.y));
    return sum * 0.125;
}

float4 ps_blur_up(VsOut i) : SV_Target {
    float2 d = texel * offset;
    float4 sum = 0.0;
    sum += TexSharp.Sample(LinearClamp, i.uv + float2(-d.x * 2.0, 0.0));
    sum += TexSharp.Sample(LinearClamp, i.uv + float2( d.x * 2.0, 0.0));
    sum += TexSharp.Sample(LinearClamp, i.uv + float2(0.0, -d.y * 2.0));
    sum += TexSharp.Sample(LinearClamp, i.uv + float2(0.0,  d.y * 2.0));
    sum += TexSharp.Sample(LinearClamp, i.uv + float2(-d.x, -d.y)) * 2.0;
    sum += TexSharp.Sample(LinearClamp, i.uv + float2( d.x, -d.y)) * 2.0;
    sum += TexSharp.Sample(LinearClamp, i.uv + float2(-d.x,  d.y)) * 2.0;
    sum += TexSharp.Sample(LinearClamp, i.uv + float2( d.x,  d.y)) * 2.0;
    return sum / 12.0;
}

// --- Liquid Glass optical refraction, chromatic dispersion, and Fresnel specular ---

struct GlassRect {
    float4 rect;   // x, y, w, h in physical pixels
    float4 extra;  // x = corner radius (px), y..w reserved
};

cbuffer LiquidCB : register(b0) {
    float2 screen_size;     // physical overlay width, height
    float2 pointer_pos;     // physical pointer x, y (-10000 when absent)
    float4 tint_top;        // straight RGBA
    float4 tint_bot;        // straight RGBA
    float4 params;          // x = scale, y = rim_alpha, z = dark (1 or 0), w = shape count
    GlassRect shapes[24];
};

float sd_round_rect(float2 p, float2 center, float2 half_size, float r, out float2 q_out) {
    float2 q = abs(p - center) - (half_size - r);
    q_out = q;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

float4 ps_liquid(VsOut i) : SV_Target {
    float2 p = i.pos.xy;
    int count = (int)params.w;

    // Pick the topmost active shape containing `p` (with a 2.5 px bleed so DWM's GeometricClip AA never sees empty pixels).
    int hit = -1;
    float hit_d = 1e9;
    float2 hit_q = 0.0;
    float2 hit_center = 0.0;
    float2 hit_half = 0.0;
    float4 hit_rect = 0.0;
    float hit_has_bg = 1.0;

    [loop]
    for (int k = 0; k < count; ++k) {
        float4 r4 = shapes[k].rect;
        if (p.x < r4.x - 3.0 || p.x > r4.x + r4.z + 3.0 || p.y < r4.y - 3.0 || p.y > r4.y + r4.w + 3.0) {
            continue;
        }
        float2 hs = r4.zw * 0.5;
        float2 c = r4.xy + hs;
        float rad = min(shapes[k].extra.x, min(hs.x, hs.y));
        float2 q;
        float d = sd_round_rect(p, c, hs, rad, q);
        if (d <= 2.5) {
            hit = k;
            hit_d = d;
            hit_q = q;
            hit_center = c;
            hit_half = hs;
            hit_rect = r4;
            hit_has_bg = shapes[k].extra.y;
        }
    }

    if (hit < 0) {
        return float4(0.0, 0.0, 0.0, 0.0);
    }

    float scale = max(params.x, 0.5);
    float rim_alpha = params.y;
    float dark = params.z;

    // Analytical outward normal of the rounded rectangle SDF.
    float2 rel = p - hit_center;
    float2 sgn = float2(rel.x >= 0.0 ? 1.0 : -1.0, rel.y >= 0.0 ? 1.0 : -1.0);
    float2 n;
    if (hit_q.x > 0.0 && hit_q.y > 0.0) {
        n = normalize(hit_q) * sgn;
    } else if (hit_q.x > hit_q.y) {
        n = float2(sgn.x, 0.0);
    } else {
        n = float2(0.0, sgn.y);
    }

    // Distinguish small pills/dock controls from large text-heavy panels (Settings, Start, Quick Settings).
    float min_dim = min(hit_rect.z, hit_rect.w) / scale;
    float panel_t = smoothstep(68.0, 155.0, min_dim);

    // Convex lens profile: flat and cleanly readable in the center, curved refracting dome along the outer rim.
    float edge_dist = max(-hit_d, 0.0);
    float rim_target = lerp(13.0, 18.0, panel_t) * scale;
    float rim_w = min(rim_target, min(hit_half.x, hit_half.y) * 0.58);
    float t = saturate(1.0 - edge_dist / max(rim_w, 1.0));
    float bend = t * t * (3.0 - 2.0 * t);

    // Gentle convex-lens displacement + ultra-subtle chromatic dispersion (no RGB text fringing).
    float refract_px = bend * lerp(10.0, 8.5, panel_t) * scale;
    float disp_px = bend * lerp(0.55, 0.25, panel_t) * scale;
    float2 inv = 1.0 / max(screen_size, float2(1.0, 1.0));
    float2 uv_r = saturate((p - n * (refract_px - disp_px)) * inv);
    float2 uv_g = saturate((p - n * refract_px) * inv);
    float2 uv_b = saturate((p - n * (refract_px + disp_px)) * inv);

    float3 luma_w = float3(0.2126, 0.7152, 0.0722);
    float v_frac = saturate((p.y - hit_rect.y) / max(hit_rect.w, 1.0));
    float4 tint = lerp(tint_top, tint_bot, v_frac);
    float3 bg = tint.rgb;
    float3 col = tint.rgb;

    if (hit_has_bg > 0.5) {
        float3 sharp_s = float3(
            TexSharp.Sample(LinearClamp, uv_r).r,
            TexSharp.Sample(LinearClamp, uv_g).g,
            TexSharp.Sample(LinearClamp, uv_b).b
        );
        float3 soft_s = float3(
            TexSoft.Sample(LinearClamp, uv_r).r,
            TexSoft.Sample(LinearClamp, uv_g).g,
            TexSoft.Sample(LinearClamp, uv_b).b
        );
        float3 deep_s = float3(
            TexBlur.Sample(LinearClamp, uv_r).r,
            TexBlur.Sample(LinearClamp, uv_g).g,
            TexBlur.Sample(LinearClamp, uv_b).b
        );

        // Large panels dissolve background text completely (deep optical blur in the center, soft-blurred
        // refraction at the bevel, zero raw sharp text bleed). Small pills allow a touch of crisp edge refraction.
        float3 center_bg = lerp(deep_s, soft_s, lerp(0.20, 0.0, panel_t));
        float3 pill_rim_bg = lerp(soft_s, sharp_s, 0.25 * bend);
        float3 panel_rim_bg = lerp(deep_s, soft_s, 0.72 * bend);
        float3 rim_bg = lerp(pill_rim_bg, panel_rim_bg, panel_t);
        bg = lerp(center_bg, rim_bg, pow(bend, lerp(0.95, 1.25, panel_t)));

        // Optical vibrancy: match/exceed Live glass saturation so background colors glow richly through the glass.
        float lum = dot(bg, luma_w);
        float sat = dark > 0.5 ? lerp(1.62, 1.50, panel_t) : lerp(1.42, 1.32, panel_t);
        bg = saturate(lerp(float3(lum, lum, lum), bg, sat));

        // Luminance-preserving optical transmission: keeps vibrant background hues glowing through the glass
        // instead of drowning them under opaque black paint, while softly capping glare so text stays crisp.
        float bg_lum = dot(bg, luma_w);
        if (dark > 0.5) {
            float cap = lerp(0.48, 0.36, panel_t);
            float soft_lum = bg_lum / sqrt(1.0 + (bg_lum / cap) * (bg_lum / cap));
            bg *= soft_lum / max(bg_lum, 1e-4);
        } else {
            float floor_l = lerp(0.56, 0.68, panel_t);
            if (bg_lum < floor_l) {
                float lift = (floor_l - bg_lum) * lerp(0.45, 0.62, panel_t);
                bg = saturate(bg + lift);
            }
        }

        // Light, clean glass tint that honors the user's Tint slider while preserving luminous color behind it.
        float tint_scale = dark > 0.5 ? lerp(0.50, 0.62, panel_t) : lerp(0.56, 0.66, panel_t);
        float alpha = saturate(tint.a * tint_scale);
        // Keep the curved outer lens rim clearer so refracted light catches visibly along the bevel.
        alpha *= lerp(1.0, lerp(0.70, 0.80, panel_t), bend);
        col = lerp(bg, tint.rgb, alpha);
    }

    // Subtle upper glass meniscus gloss (pinned to the top 18 px so tall panels never get a milky wash).
    float top_gloss = smoothstep(min(hit_rect.w * 0.38, 18.0 * scale), 0.0, p.y - hit_rect.y) * (1.0 - bend * 0.45);
    col += lerp(float3(1.0, 1.0, 1.0), saturate(bg * 1.5 + 0.28), 0.45) * top_gloss * (dark > 0.5 ? 0.024 : 0.065);

    // Apple-style machined glass rim: razor-thin 1 px hairline tinted by the refracted background,
    // with tight diagonal specular arcs concentrated on the curved corners instead of a solid white outline.
    if (rim_alpha > 0.001) {
        float outer_line = smoothstep(1.15 * scale, 0.0, edge_dist);
        float inner_bevel = smoothstep(3.4 * scale, 0.0, edge_dist) * (1.0 - outer_line * 0.65);
        float2 l1 = normalize(float2(-0.72, -0.69));
        float2 l2 = normalize(float2( 0.72,  0.69));
        float spec1 = pow(saturate(dot(n, l1)), 7.0);
        float spec2 = pow(saturate(dot(n, l2)), 8.0) * 0.58;
        float spec = max(spec1, spec2);

        // Delicate pointer-reactive specular shimmer along the 1 px rim.
        float pdist = length(p - pointer_pos);
        float pglint = exp(-pdist / (85.0 * scale)) * outer_line * 0.38;

        // Rim catches light from the glass behind it so dark areas stay smoked-glass instead of chalk white.
        float edge_lum = dot(bg, luma_w);
        float env_mod = dark > 0.5 ? lerp(0.58, 1.0, saturate(edge_lum * 2.4)) : 1.0;
        float3 rim_tint = lerp(saturate(bg * 2.2 + 0.18), float3(1.0, 1.0, 1.0), 0.28 + 0.48 * spec);
        float rim_strength = (0.11 + spec1 * 0.64 + spec2 * 0.42) * outer_line
                           + (spec1 * 0.14 + spec2 * 0.08) * inner_bevel
                           + pglint;
        col += rim_tint * rim_strength * rim_alpha * env_mod;
    }

    return float4(saturate(col), 1.0);
}
