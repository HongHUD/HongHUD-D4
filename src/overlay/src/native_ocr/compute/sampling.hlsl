// CPU-provided pixel-centre coordinates. Use the original BGRA crop once
// for both networks. The last column in a short text row is followed by
// exact model zeros, independent of what the previous dispatch wrote.
Buffer<uint> frame : register(t1);
StructuredBuffer<uint2> axes : register(t2);
StructuredBuffer<float4> norm : register(t3);
RWStructuredBuffer<float4> tensor : register(u0);
cbuffer Sampling : register(b0) {
    uint pitch, width, height, kind;
    uint xOffset, dstOffset, unused0, unused1;
};

float3 bgr(uint pixel) {
    return float3(pixel & 255, (pixel >> 8) & 255, (pixel >> 16) & 255);
}

uint3 interpolate(uint2 x, uint2 y) {
    uint2 xx = uint2(x.x & 65535, x.x >> 16);
    uint2 yy = uint2(y.x & 65535, y.x >> 16) * pitch;
    float3 left = bgr(frame[yy.x + xx.x]);
    float3 right = bgr(frame[yy.x + xx.y]);
    float3 lowerLeft = bgr(frame[yy.y + xx.x]);
    float3 lowerRight = bgr(frame[yy.y + xx.y]);
    // Match Rust's separate multiply and add, including half-integer ties.
    precise float3 top = left + (right - left) * asfloat(x.y);
    precise float3 bottom = lowerLeft + (lowerRight - lowerLeft) * asfloat(x.y);
    precise float3 v = top + (bottom - top) * asfloat(y.y);
    uint3 integer = (uint3)v;
    precise float3 frac = v - (float3)integer;
    return integer + (uint3)(frac >= 0.5);
}

// Detector rows are multiples of 32. Pack four BGR triples into the space
// immediately after the first convolution's output. Neither input nor
// first activation needs another long-lived GPU allocation.
[numthreads(32,4,1)]
void sampleDetector(uint3 id : SV_DispatchThreadID) {
    if (id.x >= width / 4 || id.y >= height) return;
    uint4 pixels;
    uint2 y = axes[width + id.y];
    [unroll] for (uint i = 0; i < 4; ++i) {
        uint3 index = interpolate(axes[id.x * 4 + i], y);
        pixels[i] = index.x | (index.y << 8) | (index.z << 16);
    }
    tensor[dstOffset + id.y * (width / 4) + id.x] = asfloat(pixels);
}

[numthreads(32,8,1)]
void sampleText(uint3 id : SV_DispatchThreadID) {
    if (id.x >= width || id.y >= height) return;
    uint base = xOffset + id.z * (width + height);
    uint2 x = axes[base + id.x];
    precise float3 values = 0;
    if (x.x != 0xffffffff) {
        uint3 index = interpolate(x, axes[base + width + id.y]);
        values = float3(norm[index.x].w, norm[index.y].w, norm[index.z].w);
        if (kind == 2) {
            precise float vRed = (values.z - max(values.x, values.y)) * 1.65f - 1.0f;
            values = clamp(vRed, -1., 1.);
        }
    }
    uint i = dstOffset + (id.z * height + id.y) * width + id.x;
    tensor[i] = float4(values, 0.);
}
