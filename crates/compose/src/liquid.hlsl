// Apple-style Crystal Liquid Glass HLSL shaders (Shader Model 5.0).
// Full-surface optical refraction using circular-lens perimeter displacement, per-channel RGB
// chromatic dispersion, crisp zero-blur pills, subtle readability micro-frost on large panels,
// and machined opposing-diagonal specular rims. Backed by WCA_EXCLUDED_FROM_DDA live capture
// (keeping WDA_NONE so snips and WGC captures still see Smooth) or sharp unblurred wallpaper.

Texture2D TexSharp : register(t0);
Texture2D TexHalf  : register(t1);
Texture2D TexSoft  : register(t2);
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

// --- Dual-Kawase subtle micro-frost passes (used only in the interior of large text panels) ---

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

// --- Full-surface Crystal Liquid Glass shader ---

struct GlassRect {
    float4 rect;   // x, y, w, h in physical pixels (root-local)
    float4 extra;  // x = corner radius (px), y = has_backdrop (1 or 0), zw = screen-space lift offset (dx, dy)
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

    // Pick the topmost active shape containing `p`. Only allow a 2.5 px AA bleed outside a shape
    // when no underlying panel covers `p` (`hit < 0`), so overlapping popups never stamp a ghost rim.
    int hit = -1;
    float hit_d = 1e9;
    float2 hit_q = 0.0;
    float2 hit_center = 0.0;
    float2 hit_half = 0.0;
    float4 hit_rect = 0.0;
    float hit_has_bg = 1.0;
    float2 hit_lift = 0.0;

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
        if (d <= 0.0 || (hit < 0 && d <= 2.5)) {
            hit = k;
            hit_d = d;
            hit_q = q;
            hit_center = c;
            hit_half = hs;
            hit_rect = r4;
            hit_has_bg = shapes[k].extra.y;
            hit_lift = shapes[k].extra.zw;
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

    float min_dim = min(hit_rect.z, hit_rect.w) / scale;
    float panel_t = smoothstep(72.0, 175.0, min_dim);

    // Smooth convex glass dome cross-section: flat 0 in the interior (zero distortion, crystal clear),
    // curving smoothly toward the rounded lip with strictly bounded slope so pixels never fold or streak.
    float edge_dist = max(-hit_d, 0.0);
    float rim_target = lerp(13.0, 22.0, panel_t) * scale;
    float rim_w = min(rim_target, min(hit_half.x, hit_half.y) * lerp(0.58, 0.40, panel_t));
    float t = saturate(1.0 - edge_dist / max(rim_w, 1.0));
    float profile = t * t * (1.25 - 0.25 * t);

    // Rounded-corner factor: 1.0 on curved corners, 0.0 on flat horizontal/vertical sides.
    float corner = saturate(min(abs(n.x), abs(n.y)) * 2.2);

    float3 luma_w = float3(0.2126, 0.7152, 0.0722);
    float v_frac = saturate((p.y - hit_rect.y) / max(hit_rect.w, 1.0));
    float4 tint = lerp(tint_top, tint_bot, v_frac);

    // Match the visual's lifted screen-space coordinate so hovering a pill refracts what is actually behind it.
    float2 p_screen = p + hit_lift;
    float3 col = tint.rgb;
    float3 env_col = tint.rgb;

    if (hit_has_bg > 0.5) {
        // Converging convex-lens refraction (+n pulls surrounding background smoothly into the curved lip,
        // keeping ds/dy >= 1 everywhere so high-contrast details & cursors can never stretch into streaks).
        float refract_px = lerp(10.0, 15.0, panel_t) * scale;
        float2 disp = n * (refract_px * profile);
        float ca = lerp(0.04, 0.22, corner);
        float2 inv = 1.0 / max(screen_size, float2(1.0, 1.0));

        float2 uv_r = saturate((p_screen + disp * (1.0 + ca)) * inv);
        float2 uv_g = saturate((p_screen + disp) * inv);
        float2 uv_b = saturate((p_screen + disp * (1.0 - ca)) * inv);

        float3 sharp_bg = float3(
            TexSharp.Sample(LinearClamp, uv_r).r,
            TexSharp.Sample(LinearClamp, uv_g).g,
            TexSharp.Sample(LinearClamp, uv_b).b
        );
        float3 half_bg = float3(
            TexHalf.Sample(LinearClamp, uv_r).r,
            TexHalf.Sample(LinearClamp, uv_g).g,
            TexHalf.Sample(LinearClamp, uv_b).b
        );

        // Pills use ~2.2 px crisp optical defocus in the center (melts sharp background letters like
        // "Settings" while staying crystal-clear and glassy) and sharpen right into the curved lens lip.
        // Large text panels use ~5.5 px optical frost in the interior and clear refracting rims.
        float3 pill_bg = lerp(half_bg, sharp_bg, smoothstep(0.18, 0.88, profile) * 0.68);
        float3 bg = pill_bg;
        if (panel_t > 0.001) {
            float3 soft_bg = float3(
                TexSoft.Sample(LinearClamp, uv_r).r,
                TexSoft.Sample(LinearClamp, uv_g).g,
                TexSoft.Sample(LinearClamp, uv_b).b
            );
            float3 panel_bg = lerp(soft_bg, half_bg, smoothstep(0.15, 0.85, profile));
            bg = lerp(pill_bg, panel_bg, panel_t);
        }

        // Vivid optical glass transmission (slight brightness & saturation lift like real crystal).
        float lum = dot(bg, luma_w);
        float sat = dark > 0.5 ? lerp(1.42, 1.28, panel_t) : lerp(1.30, 1.22, panel_t);
        bg = saturate(lerp(float3(lum, lum, lum), bg, sat) * (dark > 0.5 ? 1.06 : 1.03));

        // Gentle curved-lip caustic brilliance (glass rim concentrates light along the dome curve).
        bg = saturate(bg * (1.0 + profile * lerp(0.14, 0.10, panel_t)));
        env_col = bg;

        // Soft readability safeguard on extreme-contrast windows behind large panels (keeps Settings legible).
        float bg_lum = dot(bg, luma_w);
        if (dark > 0.5) {
            float cap = lerp(0.86, 0.54, panel_t);
            float soft_lum = bg_lum / sqrt(1.0 + (bg_lum / cap) * (bg_lum / cap));
            bg *= soft_lum / max(bg_lum, 1e-4);
        } else {
            float floor_l = lerp(0.32, 0.62, panel_t);
            if (bg_lum < floor_l) {
                bg = saturate(bg + (floor_l - bg_lum) * lerp(0.28, 0.52, panel_t));
            }
        }

        // Sheer glass tint driven smoothly by the user's Tint slider.
        float tint_scale = dark > 0.5 ? lerp(0.32, 0.56, panel_t) : lerp(0.28, 0.48, panel_t);
        float tint_mix = saturate(tint.a * tint_scale) * (1.0 - profile * 0.35);
        col = lerp(bg, tint.rgb, tint_mix);
    }

    // Subtle upper glass meniscus sheen (tight to the top lip).
    float top_gloss = smoothstep(min(hit_rect.w * 0.34, 15.0 * scale), 0.0, p.y - hit_rect.y) * (1.0 - profile * 0.35);
    float gloss_a = top_gloss * (dark > 0.5 ? 0.04 : 0.085);
    col = lerp(col, lerp(float3(1.0, 1.0, 1.0), saturate(env_col * 1.35 + 0.35), 0.3), gloss_a);

    // Subtle internal curved-lip depth shading on the unlit side.
    float2 l1 = normalize(float2(-0.72, -0.69));
    float2 l2 = normalize(float2( 0.72,  0.69));
    float lit = saturate(dot(n, l1));
    float shade_band = smoothstep(0.0, rim_w * 0.45, edge_dist) * (1.0 - smoothstep(rim_w * 0.45, rim_w * 1.1, edge_dist));
    col *= 1.0 - (dark > 0.5 ? 0.045 : 0.025) * shade_band * (1.0 - lit);

    // Apple-style machined glass rim: crisp 1.2 px outer hairline, opposing-diagonal corner specular arcs,
    // delicate inner bevel, and responsive cursor-tracking rim shimmer.
    if (rim_alpha > 0.001) {
        float outer_line = smoothstep(1.2 * scale, 0.0, edge_dist);
        float inner_bevel = smoothstep(3.8 * scale, 0.0, edge_dist) * (1.0 - outer_line * 0.65);
        float spec1 = pow(lit, 5.0);
        float spec2 = pow(saturate(dot(n, l2)), 6.0) * 0.68;
        float spec = max(spec1, spec2);

        float pdist = length(p_screen - pointer_pos);
        float pglint = exp(-pdist / (76.0 * scale)) * outer_line * 0.65;

        float edge_lum = dot(env_col, luma_w);
        float env_mod = dark > 0.5 ? lerp(0.72, 1.0, saturate(edge_lum * 2.0)) : 1.0;
        float3 rim_tint = lerp(saturate(env_col * 1.8 + 0.36), float3(1.0, 1.0, 1.0), 0.46 + 0.44 * spec);
        float rim_strength = (0.18 + spec1 * 0.80 + spec2 * 0.56) * outer_line
                           + (0.04 + spec1 * 0.18 + spec2 * 0.11) * inner_bevel
                           + pglint;
        float rim_a = saturate(rim_strength * rim_alpha * env_mod);
        col = lerp(col, rim_tint, rim_a);
    }

    return float4(saturate(col), 1.0);
}
