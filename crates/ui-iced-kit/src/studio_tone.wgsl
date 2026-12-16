// Real-time GPU tone, color, and local-mask fragment shader for Canvas Studio Dialogs (`L5`).
// Mirrors `engine-painter::camera_raw::eval_camera_raw_pixel` for exact GPU/CPU color parity.

struct StudioToneUniforms {
    // x = exposure, y = contrast, z = highlights, w = shadows
    light: vec4<f32>,
    // x = whites, y = blacks, z = temperature, w = tint
    wb_ends: vec4<f32>,
    // x = vibrance, y = saturation, z = clarity, w = dehaze
    color_detail: vec4<f32>,
    // x = curve_highlights, y = curve_lights, z = curve_darks, w = curve_shadows
    curve: vec4<f32>,
    // x = vignette, y = vignette_midpoint, z = vignette_feather, w = mask_opacity
    vignette_mask: vec4<f32>,
};

@group(0) @binding(0) var<uniform> U: StudioToneUniforms;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var mask_tex: texture_2d<f32>;
@group(0) @binding(3) var tex_sampler: sampler;

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        return c / 12.92;
    }
    return pow((c + 0.055) / 1.055, 2.4);
}

fn linear_to_srgb(c: f32) -> f32 {
    let cl = clamp(c, 0.0, 1.0);
    if cl <= 0.0031308 {
        return cl * 12.92;
    }
    return 1.055 * pow(cl, 1.0 / 2.4) - 0.055;
}

@fragment
fn fs_main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {
    let src = textureSample(src_tex, tex_sampler, uv);
    if src.a <= 0.0001 {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }

    let temp = U.wb_ends.z;
    let tint = U.wb_ends.w;
    let wb_r = pow(2.0, temp * 0.006 + tint * 0.002);
    let wb_g = pow(2.0, -tint * 0.004);
    let wb_b = pow(2.0, -temp * 0.006 + tint * 0.002);
    let exp_gain = pow(2.0, clamp(U.light.x, -5.0, 5.0));

    var r = linear_to_srgb(clamp(srgb_to_linear(src.r) * wb_r * exp_gain, 0.0, 1.0));
    var g = linear_to_srgb(clamp(srgb_to_linear(src.g) * wb_g * exp_gain, 0.0, 1.0));
    var b = linear_to_srgb(clamp(srgb_to_linear(src.b) * wb_b * exp_gain, 0.0, 1.0));

    let lum = clamp(0.2126 * r + 0.7152 * g + 0.0722 * b, 0.0, 1.0);
    let shadow_w = (1.0 - lum) * (1.0 - lum);
    let highlight_w = lum * lum;
    let black_w = (1.0 - min(lum * 2.5, 1.0)) * (1.0 - min(lum * 2.5, 1.0));
    let white_t = max(lum - 0.6, 0.0) / 0.4;
    let white_w = white_t * white_t;
    let dark_w = max(1.0 - min(abs(lum - 0.25) * 4.0, 1.0), 0.0);
    let light_w = max(1.0 - min(abs(lum - 0.75) * 4.0, 1.0), 0.0);

    let tone_delta = (U.light.w * 0.0035 + U.curve.w * 0.0025) * shadow_w
        + (U.light.z * 0.0035 + U.curve.x * 0.0025) * highlight_w
        + (U.wb_ends.y * 0.0030) * black_w
        + (U.wb_ends.x * 0.0030) * white_w
        + (U.curve.z * 0.0025) * dark_w
        + (U.curve.y * 0.0025) * light_w
        - (U.color_detail.w * 0.0020) * (1.0 - lum * 0.5);

    r = clamp(r + tone_delta, 0.0, 1.0);
    g = clamp(g + tone_delta, 0.0, 1.0);
    b = clamp(b + tone_delta, 0.0, 1.0);

    let c_amt = (U.light.y + U.color_detail.z * 0.35 + U.color_detail.w * 0.30) * 0.01;
    let factor = max(1.0 + c_amt, 0.05);
    r = clamp((r - 0.5) * factor + 0.5, 0.0, 1.0);
    g = clamp((g - 0.5) * factor + 0.5, 0.0, 1.0);
    b = clamp((b - 0.5) * factor + 0.5, 0.0, 1.0);

    let lum2 = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let cur_sat = max(r, max(g, b)) - min(r, min(g, b));
    let sat_scale = max(1.0 + U.color_detail.y * 0.01 + (U.color_detail.x * 0.01) * (1.0 - cur_sat), 0.0);
    r = clamp(lum2 + (r - lum2) * sat_scale, 0.0, 1.0);
    g = clamp(lum2 + (g - lum2) * sat_scale, 0.0, 1.0);
    b = clamp(lum2 + (b - lum2) * sat_scale, 0.0, 1.0);

    if abs(U.vignette_mask.x) > 0.0001 {
        let d = length((uv - vec2<f32>(0.5, 0.5)) * 2.0);
        let mid = clamp(U.vignette_mask.y * 0.01, 0.05, 0.95);
        let feather = clamp(U.vignette_mask.z * 0.01, 0.05, 1.0);
        let t = clamp((d - mid) / max(feather, 0.05), 0.0, 1.0);
        let smooth_t = t * t * (3.0 - 2.0 * t);
        let vig = clamp(1.0 + (U.vignette_mask.x * 0.01) * smooth_t, 0.0, 2.0);
        r = clamp(r * vig, 0.0, 1.0);
        g = clamp(g * vig, 0.0, 1.0);
        b = clamp(b * vig, 0.0, 1.0);
    }

    let mask_sample = textureSample(mask_tex, tex_sampler, uv);
    let m_alpha = clamp(mask_sample.a * U.vignette_mask.w, 0.0, 1.0);
    let out_rgb = mix(vec3<f32>(r, g, b), mask_sample.rgb, m_alpha);
    return vec4<f32>(out_rgb, src.a);
}
