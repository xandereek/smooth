// Apple-style Crystal Liquid Glass HLSL shaders (Shader Model 5.0).
// Full-surface optical refraction using circular-lens perimeter displacement, per-channel RGB
// chromatic dispersion, crisp zero-blur pills, subtle readability micro-frost on large panels,
// and a faint light on two opposite corners. Behind it is the live desktop without our own windows
// (behind.rs) or the sharp unblurred wallpaper.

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
    float4 extra;  // x = corner radius (px), y = how much of the backdrop is seen (0 is plain glass), and 2 more for a drop, z = how far to draw beyond it (px)
};

cbuffer LiquidCB : register(b0) {
    float2 screen_size;     // physical overlay width, height
    float2 pointer_pos;     // physical pointer x, y (-10000 when absent)
    float4 tint_top;        // straight RGBA
    float4 tint_bot;        // straight RGBA
    float4 params;          // x = scale, y = rim_alpha, z = dark (1 or 0), w = shape count
    float4 neck;            // xy = its middle, z = how far around it two shapes melt into one (0: nowhere), w = how softly (px)
    GlassRect shapes[24];
};

float sd_round_rect(float2 p, float2 center, float2 half_size, float r, out float2 q_out) {
    float2 q = abs(p - center) - (half_size - r);
    q_out = q;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

// Analytical outward normal of the rounded rectangle SDF.
float2 outward(float2 rel, float2 q) {
    float2 sgn = float2(rel.x >= 0.0 ? 1.0 : -1.0, rel.y >= 0.0 ? 1.0 : -1.0);
    if (q.x > 0.0 && q.y > 0.0) return normalize(q) * sgn;
    return q.x > q.y ? float2(sgn.x, 0.0) : float2(0.0, sgn.y);
}

// Maps `tint.a` across the full Tint slider (0% = crystal clear, ~50% default = balanced legible glass, 100% = nearly solid).
float tint_slider(float alpha, float dark) {
    float a_lo = lerp(0.56, 0.30, dark);
    return saturate((alpha - a_lo) / max(0.96 - a_lo, 0.01));
}

float glass_tint(float alpha, float panel_t, float dark) {
    float s = tint_slider(alpha, dark);
    float low = lerp(0.03, 0.06, panel_t);
    float mid = lerp(lerp(0.22, 0.38, panel_t), lerp(0.185, 0.30, panel_t), dark);
    float high = lerp(0.88, 0.93, panel_t);
    float mix_v;
    if (s <= 0.55) {
        float t = s / 0.55;
        mix_v = lerp(low, mid, 0.65 * t + 0.35 * t * t);
    } else {
        float u = (s - 0.55) / 0.45;
        mix_v = lerp(mid, high, 0.45 * u + 0.55 * u * u);
    }
    return mix_v * saturate(alpha * 10.0);
}

float4 ps_liquid(VsOut i) : SV_Target {
    float2 p = i.pos.xy;
    int count = (int)params.w;

    // Pick the topmost active shape containing `p`, or else the nearest one, and remember any glass lying beneath it.
    // The compositor cuts the glass out along its exact shape; what is drawn beyond that (BEYOND in liquid.rs) covers for being a frame late.
    int hit = -1;
    int under = -1;
    float hit_d = 1e9;
    float2 hit_q = 0.0;
    float2 hit_center = 0.0;
    float2 hit_half = 0.0;
    float4 hit_rect = 0.0;
    float hit_has_bg = 1.0;
    float hit_narrow = 0.0;
    float hit_beyond = 0.0;
    float4 under_rect = 0.0;
    float under_narrow = 0.0;

    [loop]
    for (int k = 0; k < count; ++k) {
        float4 r4 = shapes[k].rect;
        float beyond = shapes[k].extra.z;
        if (p.x < r4.x - beyond || p.x > r4.x + r4.z + beyond || p.y < r4.y - beyond || p.y > r4.y + r4.w + beyond) {
            continue;
        }
        float2 hs = r4.zw * 0.5;
        float2 c = r4.xy + hs;
        float rad = min(shapes[k].extra.x, min(hs.x, hs.y));
        float2 q;
        float d = sd_round_rect(p, c, hs, rad, q);
        if (d <= 0.0 || (hit_d > 0.0 && d <= beyond && d < hit_d)) {
            // A drop that is still inside the glass it comes out of is one with it, and not a plate below it.
            if (d <= 0.0 && hit >= 0 && hit_d <= 0.0 && shapes[hit].extra.y < 2.0) {
                under = hit;
                under_rect = hit_rect;
                under_narrow = hit_narrow;
            }
            hit = k;
            hit_d = d;
            hit_q = q;
            hit_center = c;
            hit_half = hs;
            hit_rect = r4;
            hit_has_bg = shapes[k].extra.y >= 2.0 ? shapes[k].extra.y - 2.0 : shapes[k].extra.y;
            hit_narrow = shapes[k].extra.w;
            hit_beyond = beyond;
        }
    }

    // Plain glass, see `plain` in liquid.rs.
    if (hit < 0) {
        return float4(tint_top.rgb, 1.0);
    }

    float scale = max(params.x, 0.5);
    float rim_alpha = params.y;
    float dark = saturate(params.z);

    float2 n = outward(p - hit_center, hit_q);

    // Where a drop leaves other glass both are one: a smooth union, so no lip and no light runs across the neck.
    float melt = neck.z > 0.0 ? neck.w * (1.0 - smoothstep(0.5 * neck.z, neck.z, length(p - neck.xy))) : 0.0;
    if (melt > 0.25) {
        under = -1;
        float sum = 0.0;
        float2 away = 0.0;
        [loop]
        for (int j = 0; j < count; ++j) {
            float2 half_size = shapes[j].rect.zw * 0.5;
            float2 middle = shapes[j].rect.xy + half_size;
            float2 q;
            float d = sd_round_rect(p, middle, half_size, min(shapes[j].extra.x, min(half_size.x, half_size.y)), q);
            float part = exp(min((hit_d - d) / melt, 20.0));
            sum += part;
            away += part * outward(p - middle, q);
        }
        hit_d -= melt * log(sum);
        n = away / sum;
    }

    float min_dim = min(hit_rect.z, hit_rect.w) / scale;
    float panel_t = smoothstep(72.0, 175.0, max(min_dim, hit_narrow / scale));

    // Flat in the middle, where nothing is bent, and rounder towards the edge: it bends most right at the lip.
    float edge_dist = max(-hit_d, 0.0);
    float rim_target = lerp(13.0, 14.0, panel_t) * scale;
    float rim_w = min(rim_target, min(hit_half.x, hit_half.y) * lerp(0.58, 0.40, panel_t));
    float t = saturate(1.0 - edge_dist / max(rim_w, 1.0));
    // Glass that still has far to grow is ahead of us on the screen. Its edge would be drawn where it was a moment ago, as a band
    // inside of it, so the lip and its light only come as it arrives.
    float arrives = 1.0 - smoothstep(16.0 * scale, 44.0 * scale, hit_beyond);
    float profile = t * t * arrives;

    // Rounded-corner factor: 1.0 on curved corners, 0.0 on flat horizontal/vertical sides.
    float corner = saturate(min(abs(n.x), abs(n.y)) * 2.2);

    float3 luma_w = float3(0.2126, 0.7152, 0.0722);
    float v_frac = saturate((p.y - hit_rect.y) / max(hit_rect.w, 1.0));
    float4 tint = lerp(tint_top, tint_bot, v_frac);

    float3 col = tint.rgb;

    if (hit_has_bg > 0.0) {
        // At the lip one sees what lies a little further inside, drawn out towards the edge. So nothing from beside the glass
        // shows in it, and its edge is clean also next to a strong colour. With half of `rim_w` or more it would turn over:
        // on a low bar, where the lips meet, most of what is behind it was upside down.
        float2 disp = -n * (rim_w * 0.42 * profile);
        float ca = lerp(0.02, 0.07, corner);
        float2 inv = 1.0 / max(screen_size, float2(1.0, 1.0));

        float2 uv_r = saturate((p + disp * (1.0 + ca)) * inv);
        float2 uv_g = saturate((p + disp) * inv);
        float2 uv_b = saturate((p + disp * (1.0 - ca)) * inv);

        float3 bg;
        if (under >= 0) {
            // Stacked glass: refract and frost the already-frosted glass beneath instead of raw wallpaper.
            float under_min = min(under_rect.z, under_rect.w) / scale;
            float under_pt = smoothstep(72.0, 175.0, max(under_min, under_narrow / scale));
            float3 soft_under = float3(
                TexSoft.Sample(LinearClamp, uv_r).r,
                TexSoft.Sample(LinearClamp, uv_g).g,
                TexSoft.Sample(LinearClamp, uv_b).b
            );
            float ulum = dot(soft_under, luma_w);
            float usat = lerp(lerp(1.30, 1.22, under_pt), lerp(1.42, 1.28, under_pt), dark);
            soft_under = saturate(lerp(float3(ulum, ulum, ulum), soft_under, usat) * lerp(1.03, 1.10, dark));
            float uv_frac = saturate((p.y - under_rect.y) / max(under_rect.w, 1.0));
            float4 utint = lerp(tint_top, tint_bot, uv_frac);
            float uslider = tint_slider(utint.a, dark);
            float uclear = saturate((0.55 - uslider) / 0.55) * saturate(utint.a * 10.0);
            float ubg_lum = dot(soft_under, luma_w);
            float ucap = lerp(lerp(0.54, 0.48, under_pt), lerp(0.76, 0.68, under_pt), uclear);
            float3 udark_bg = soft_under * (ubg_lum / pow(1.0 + pow(ubg_lum / ucap, 3.0), 1.0 / 3.0)) / max(ubg_lum, 1e-4);
            float ufloor_l = lerp(lerp(0.68, 0.72, under_pt), lerp(0.50, 0.56, under_pt), uclear);
            float3 ulight_bg = ubg_lum < ufloor_l ? saturate(soft_under + (ufloor_l - ubg_lum) * 0.8) : soft_under;
            float3 ubg = lerp(ulight_bg, udark_bg, dark);
            float utint_mix = glass_tint(utint.a, under_pt, dark);
            float3 base_glass = lerp(ubg, utint.rgb, utint_mix);
            // Upper glass layer sits elevated above `base_glass` with extra frost cushion.
            float3 lift = lerp(float3(0.96, 0.96, 0.98), float3(0.22, 0.22, 0.25), dark);
            bg = saturate(lerp(base_glass, lift, 0.22) * (1.0 + profile * 0.08));
        } else {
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
            // Large text panels are evenly frosted, up to the edge.
            float3 pill_bg = lerp(half_bg, sharp_bg, smoothstep(0.18, 0.88, profile) * 0.68);
            bg = pill_bg;
            if (panel_t > 0.001) {
                float3 soft_bg = float3(
                    TexSoft.Sample(LinearClamp, uv_r).r,
                    TexSoft.Sample(LinearClamp, uv_g).g,
                    TexSoft.Sample(LinearClamp, uv_b).b
                );
                // As frosted at the lip as in the middle. Clearer there, a panel seems to have a second frame inside.
                bg = lerp(pill_bg, soft_bg, panel_t);
            }

            // Vivid optical glass transmission (slight brightness & saturation lift like real crystal).
            float lum = dot(bg, luma_w);
            float sat = lerp(lerp(1.30, 1.22, panel_t), lerp(1.42, 1.28, panel_t), dark);
            bg = saturate(lerp(float3(lum, lum, lum), bg, sat) * lerp(1.03, 1.10, dark));

            // Gentle curved-lip caustic brilliance (glass rim concentrates light along the dome curve).
            bg = saturate(bg * (1.0 + profile * lerp(0.12, 0.03, panel_t)));
        }

        // Whatever is behind it, text stays at a contrast of 4.5 to 1 at the default tint: white on it in dark mode, black in light.
        // Lowering Tint below default relaxes the luminance cap/floor so the glass can go crystal clear.
        float slider = tint_slider(tint.a, dark);
        float clear_boost = saturate((0.55 - slider) / 0.55) * saturate(tint.a * 10.0);
        float bg_lum = dot(bg, luma_w);
        float cap = lerp(lerp(0.54, 0.48, panel_t), lerp(0.76, 0.68, panel_t), clear_boost);
        float soft_lum = bg_lum / pow(1.0 + pow(bg_lum / cap, 3.0), 1.0 / 3.0);
        float3 dark_bg = bg * (soft_lum / max(bg_lum, 1e-4));
        float floor_l = lerp(lerp(0.68, 0.72, panel_t), lerp(0.50, 0.56, panel_t), clear_boost);
        float3 light_bg = bg_lum < floor_l ? saturate(bg + (floor_l - bg_lum) * 0.8) : bg;
        bg = lerp(light_bg, dark_bg, dark);

        // Full-range glass tint driven smoothly by the user's Tint slider.
        float solid_t = saturate((slider - 0.55) / 0.45);
        float lip_clear = profile * lerp(0.35, 0.08, panel_t) * (1.0 - 0.85 * solid_t);
        float tint_mix = glass_tint(tint.a, panel_t, dark) * (1.0 - lip_clear);
        if (under >= 0) {
            tint_mix = saturate(tint_mix + 0.16 * (1.0 - 0.7 * solid_t));
        }
        col = lerp(tint.rgb, lerp(bg, tint.rgb, tint_mix), hit_has_bg);
    }

    // The light inside the rim. The hairline itself is drawn by the compositor (glass.rs).
    if (rim_alpha * arrives > 0.001) {
        // As measured on macOS 26: it is the colour of the glass that gets lighter, and not white that is laid over it, so on
        // dark glass there is little of it. Ours is a little brighter than that, or it gets lost on a dark desktop. It falls on the upper left corner and leaves at the opposite one; the other two
        // get next to nothing. Below and at the sides it reaches a few pixels further into the glass than at the top.
        float turn = dot(n, float2(-0.707, -0.707));
        float lit = turn * turn * (turn > 0.0 ? 1.0 : 0.85);
        float near = saturate(1.0 - edge_dist / (1.6 * scale));
        float deep = saturate(1.0 - edge_dist / (4.5 * scale));
        float glow = near * near * (0.15 + 0.85 * lit) + deep * deep * 0.45 * (1.0 - 0.7 * saturate(-n.y)) * (0.35 + 0.65 * lit);
        col += glow * arrives * rim_alpha * (0.08 + 0.28 * dot(col, luma_w));

        // And a shimmer around the pointer. Gone at 180 px (SHIMMER in liquid.rs), so that nothing has to be drawn for one
        // further away.
        float pdist = length(p - pointer_pos);
        float inner_bevel = smoothstep(3.8 * scale, 0.0, edge_dist);
        col += exp(-pdist / (76.0 * scale)) * smoothstep(180.0 * scale, 110.0 * scale, pdist) * inner_bevel * 0.16 * rim_alpha * arrives;
    }

    return float4(saturate(col), 1.0);
}

// Draws nothing where two pictures of the desktop are the same (behind.rs).
void ps_differs(VsOut i) {
    if (all(TexSharp.Load(int3(i.pos.xy, 0)).rgb == TexHalf.Load(int3(i.pos.xy, 0)).rgb)) discard;
}
