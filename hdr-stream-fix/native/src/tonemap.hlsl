// same inputs as Discord's HDR capture shader
cbuffer Constant : register(b0) {
    float scale;
    bool use_source_alpha;
    bool needs_srgb_conversion;
    bool needs_st2084;
    float shadow_lift;
    float shadow_toe;
};
SamplerState sample_type : register(s0);
Texture2D sample_texture : register(t0);

float3 pq_to_linear(float3 v) {
    float3 p = pow(abs(v), 1.0 / 78.84375);
    float3 c = pow(abs(max(p - 0.8359375, 0.0) / (18.8515625 - 18.6875 * p)), 1.0 / 0.1593017578);
    return float3(dot(float3(1.660230, -0.587548, -0.072839), c),
                  dot(float3(-0.124553, 1.132930, -0.008350), c),
                  dot(float3(-0.018155, -0.100603, 1.119000), c));
}

float4 main(float4 position : SV_POSITION, float2 uv : TEXCOORD) : SV_TARGET {
    float4 color = sample_texture.Sample(sample_type, uv);
    float3 rgb = color.rgb;
    if (needs_st2084) rgb = pq_to_linear(rgb);
    rgb = max(rgb * scale, 0.0);
    // over-bright pixels scale down as a whole so hue holds
    rgb /= max(max(rgb.r, max(rgb.g, rgb.b)), 1.0);
    if (needs_srgb_conversion)
        rgb = rgb > 0.0031308 ? 1.055 * pow(rgb, 1.0 / 2.4) - 0.055 : rgb * 12.92;
    return float4(saturate(rgb), use_source_alpha ? saturate(color.a) : 1.0);
}
