// Draws one textured quad (as a single oversized triangle) over the viewport.
// The viewport is the placement's destination rect; src_rect picks the part of the texture shown.
cbuffer Src : register(b0) { float4 src_rect; }   // left, top, width, height (normalized)
Texture2D tex : register(t0);
SamplerState smp : register(s0);
struct VsOut { float4 pos : SV_Position; float2 uv : TEXCOORD0; };
VsOut vs_main(uint id : SV_VertexID) {
    float2 t = float2((id << 1) & 2, id & 2);
    VsOut o;
    o.pos = float4(t * float2(2, -2) + float2(-1, 1), 0, 1);
    o.uv = src_rect.xy + t * src_rect.zw;
    return o;
}
float4 ps_main(VsOut i) : SV_Target { return float4(tex.Sample(smp, i.uv).rgb, 1); }
