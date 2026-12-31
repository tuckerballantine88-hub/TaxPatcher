// TaxScale spatial upscaling shaders.
//
// Compiled to DXBC at build time (build.rs, fxc) and embedded in the binary. The vertex shader
// generates a full-screen triangle from SV_VertexID, so no vertex buffer is needed. The source
// texture's own dimensions give the texel size, so no constant buffer is bound either.

Texture2D<float4> Source : register(t0);
SamplerState LinearClamp : register(s0);

struct VSOut
{
    float4 pos : SV_POSITION;
    float2 uv : TEXCOORD0;
};

VSOut VSMain(uint id : SV_VertexID)
{
    VSOut o;
    o.uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(o.uv.x * 2.0 - 1.0, 1.0 - o.uv.y * 2.0, 0.0, 1.0);
    return o;
}

// TaxScale Basic — bilinear.
float4 PSBasic(VSOut i) : SV_TARGET
{
    return Source.Sample(LinearClamp, i.uv);
}

// TaxScale Sharp — Catmull-Rom bicubic expressed as nine bilinear taps.
float4 PSBicubic(VSOut i) : SV_TARGET
{
    uint width, height;
    Source.GetDimensions(width, height);
    float2 texel = 1.0 / float2(max(width, 1), max(height, 1));

    float2 p1 = floor(i.uv / texel - 0.5) + 0.5;
    float2 f = i.uv / texel - p1;

    float2 w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    float2 w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    float2 w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    float2 w3 = f * f * (-0.5 + 0.5 * f);

    float2 w12 = w1 + w2;
    float2 offset12 = w2 / max(w12, 1e-5);

    float2 t0 = (p1 - 1.0) * texel;
    float2 t3 = (p1 + 2.0) * texel;
    float2 t12 = (p1 + offset12) * texel;

    float4 result = 0;
    result += Source.Sample(LinearClamp, float2(t0.x, t0.y)) * w0.x * w0.y;
    result += Source.Sample(LinearClamp, float2(t12.x, t0.y)) * w12.x * w0.y;
    result += Source.Sample(LinearClamp, float2(t3.x, t0.y)) * w3.x * w0.y;
    result += Source.Sample(LinearClamp, float2(t0.x, t12.y)) * w0.x * w12.y;
    result += Source.Sample(LinearClamp, float2(t12.x, t12.y)) * w12.x * w12.y;
    result += Source.Sample(LinearClamp, float2(t3.x, t12.y)) * w3.x * w12.y;
    result += Source.Sample(LinearClamp, float2(t0.x, t3.y)) * w0.x * w3.y;
    result += Source.Sample(LinearClamp, float2(t12.x, t3.y)) * w12.x * w3.y;
    result += Source.Sample(LinearClamp, float2(t3.x, t3.y)) * w3.x * w3.y;
    return saturate(result);
}

// TaxScale Sharp — contrast-adaptive sharpening. The sharpened sample is clamped to the local
// neighbourhood so edges gain definition without halos.
float4 PSSharp(VSOut i) : SV_TARGET
{
    uint width, height;
    Source.GetDimensions(width, height);
    float2 t = 1.0 / float2(max(width, 1), max(height, 1));

    float4 c = Source.Sample(LinearClamp, i.uv);
    float4 n = Source.Sample(LinearClamp, i.uv + float2(0.0, -t.y));
    float4 s = Source.Sample(LinearClamp, i.uv + float2(0.0, t.y));
    float4 e = Source.Sample(LinearClamp, i.uv + float2(t.x, 0.0));
    float4 w = Source.Sample(LinearClamp, i.uv + float2(-t.x, 0.0));

    float4 mn = min(c, min(min(n, s), min(e, w)));
    float4 mx = max(c, max(max(n, s), max(e, w)));

    float4 sharpened = c + (c * 4.0 - n - s - e - w) * 0.15;
    return clamp(sharpened, mn, mx);
}
