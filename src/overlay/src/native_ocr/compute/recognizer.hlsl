// FP32 channel-last equipment OCR. The scratch tensor is always [N,H,W,C/4].
StructuredBuffer<float4> weights : register(t0);
RWStructuredBuffer<float4> scratch : register(u0);
RWStructuredBuffer<uint> tokens : register(u1);
cbuffer Step : register(b0) {
    uint src, dst, coeff, in4;
    uint out4, inW, inH, images;
    uint outW, outH, mode, residual;
    uint gates, pixels, extra, reserved;
};

// GELU = x * Phi(x). Approximate erf as in Abramowitz & Stegun 7.1.26,
// evaluating the small erfc tail directly for negative x. GPU exp and
// the changed FP32 summation order require token-by-token validation.
float4 gelu(float4 x) {
    float4 a = abs(x) * 0.7071067811865475;
    float4 t = rcp(1.0 + 0.3275911 * a);
    float4 q = 1.061405429 * t - 1.453152027;
    q = q * t + 1.421413741;
    q = q * t - 0.284496736;
    q = q * t + 0.254829592;
    float4 halfTail = 0.5 * q * t * exp2(-0.7213475204444817 * x * x);
    return x * ((x >= 0.0) ? 1.0 - halfTail : halfTail);
}
float4 hardSwish(float4 x) {
    return x * saturate(x * 0.1666666716337204 + 0.5);
}

[numthreads(16,4,1)]
void first(uint3 id:SV_DispatchThreadID) {
    if (id.x >= outW) return;
    uint row = (id.z * 24 + id.y) * outW + id.x;
    float4 acc[6];
    [unroll] for (uint i = 0; i < 6; i++) acc[i] = weights[coeff + i];
    [unroll] for (uint dy = 0; dy < 3; dy++) {
        [unroll] for (uint dx = 0; dx < 3; dx++) {
            uint x = 2 * id.x + dx - 1;
            uint y = 2 * id.y + dy - 1;
            if (x < inW && y < 48) {
                uint at = src + (id.z * 48 + y) * inW + x;
                [unroll] for (uint c = 0; c < 3; c++) {
                    float v = scratch[at][c];
                    uint w = coeff + 6 + ((dy * 3 + dx) * 3 + c) * 6;
                    [unroll] for (uint j = 0; j < 6; j++) acc[j] = mad(v, weights[w+j], acc[j]);
                }
            }
        }
    }
    [unroll] for (uint k = 0; k < 6; k++) scratch[dst + row * 6 + k] = gelu(acc[k]);
}

void accumulate4(float4 v, float4 a, float4 b, float4 c, float4 d, inout float4 sum) {
    sum = mad(v.x, a, sum);
    sum = mad(v.y, b, sum);
    sum = mad(v.z, c, sum);
    sum = mad(v.w, d, sum);
}

[numthreads(12,8,1)]
void second(uint3 group:SV_GroupID, uint3 lane:SV_GroupThreadID) {
    uint x = group.x * 32 + lane.y * 4;
    if (x >= outW) return;
    uint at = dst + ((group.z * 12 + group.y) * outW + x) * 12 + lane.x;
    float4 v0 = weights[coeff+lane.x], v1 = v0, v2 = v0, v3 = v0;
    [unroll] for (uint dy = 0; dy < 3; dy++) {
        uint sy = 2*group.y + dy - 1;
        if (sy >= 24) continue;
        [unroll] for (uint dx = 0; dx < 3; dx++) {
            uint sx = 2*x + dx - 1;
            uint pos = src + ((group.z * 24 + sy) * inW + sx) * 6;
            uint w = coeff + 12 + (dy * 3 + dx) * 24 * 12 + lane.x;
            [loop] for (uint k = 0; k < 6; k++) {
                float4 a = weights[w], b = weights[w+12], c = weights[w+24], d = weights[w+36];
                if (sx < inW) accumulate4(scratch[pos], a,b,c,d, v0);
                if (sx+2 < inW) accumulate4(scratch[pos+12], a,b,c,d, v1);
                if (sx+4 < inW) accumulate4(scratch[pos+24], a,b,c,d, v2);
                if (sx+6 < inW) accumulate4(scratch[pos+36], a,b,c,d, v3);
                w += 48; pos++;
            }
        }
    }
    scratch[at] = v0;
    if (x+1 < outW) scratch[at+12] = v1;
    if (x+2 < outW) scratch[at+24] = v2;
    if (x+3 < outW) scratch[at+36] = v3;
}

[numthreads(128,1,1)]
void depth(uint3 id:SV_DispatchThreadID) {
    uint span = outW * in4;
    if (id.x >= span) return;
    uint x = id.x / in4, ch = id.x - x * in4;
    float4 v = weights[coeff + ch];
    [unroll] for (uint dy = 0; dy < 3; dy++) {
        uint sy = id.y * mode + dy - 1;
        if (sy < inH) {
            uint pos = src + (id.z * inH + sy) * span + id.x;
            [unroll] for (uint dx = 0; dx < 3; dx++) {
                if (x + dx - 1 < inW) {
                    v = mad(scratch[pos + (dx - 1) * in4],
                            weights[coeff + (dy * 3 + dx + 1) * in4 + ch], v);
                }
            }
        }
    }
    scratch[dst + (id.z * outH + id.y) * span + id.x] = v;
}

// Means share one reduction group per four adjacent channel vectors.
// Every supported channel count (12, 24, 40) is a multiple of four.
groupshared float4 partial[256];
[numthreads(128,1,1)]
void mean(uint3 gp:SV_GroupID, uint lane:SV_GroupIndex) {
    uint c = gp.x*4 + lane%4;
    uint offset = lane/4;
    float4 s=0.0;
    uint base=src+gp.y*pixels*in4+c;
    for(uint p=offset;p<pixels;p+=32) s+=scratch[base+p*in4];
    partial[lane] = s;
    GroupMemoryBarrierWithGroupSync();
    [unroll] for (uint size = 64; size >= 4; size >>= 1) {
        if (lane<size) partial[lane] += partial[lane+size];
        GroupMemoryBarrierWithGroupSync();
    }
    if (lane < 4) scratch[dst + gp.y * in4 + c] = partial[lane] / (float)pixels;
}

// The two channel-gating matrices are small. Split their input dimensions
// across threads and keep the intermediate ReLU in the same workgroup.
[numthreads(16,16,1)]
void excite(uint3 gp:SV_GroupID, uint3 lane:SV_GroupThreadID, uint tid:SV_GroupIndex) {
    uint ch = lane.x, offset = lane.y;
    float4 v = 0;
    if (ch < out4) {
        [unroll] for (uint i=0; i<3; i++) {
            uint col = offset + i * 16;
            if (col < in4) {
                uint w = coeff + (col*4+1) * out4 + ch;
                accumulate4(scratch[src+gp.x*in4+col], weights[w], weights[w+out4],
                             weights[w+2*out4], weights[w+3*out4], v);
            }
        }
    }
    partial[tid] = v;
    GroupMemoryBarrierWithGroupSync();
    [unroll] for(uint d=8;d>0;d>>=1) {
        if (offset<d) partial[tid] += partial[tid + d*16];
        GroupMemoryBarrierWithGroupSync();
    }
    if (offset == 0 && ch < out4) partial[ch] = max(partial[ch]+weights[coeff+ch], 0.0);
    GroupMemoryBarrierWithGroupSync();
    uint outIndex = tid%64, start=tid/64;
    v=0;
    if (outIndex < in4) {
        [unroll] for (uint i=0; i<3; i++) {
            uint col = start + i*4;
            if (col<out4) {
                uint w=extra+(col*4+1)*in4 + outIndex;
                accumulate4(partial[col],weights[w],weights[w+in4],weights[w+2*in4],weights[w+3*in4],v);
            }
        }
    }
    GroupMemoryBarrierWithGroupSync();
    partial[tid] = v;
    GroupMemoryBarrierWithGroupSync();
    if (tid<in4) {
        float4 z = partial[tid] + partial[tid+64] + partial[tid+128] + partial[tid+192] + weights[extra+tid];
        scratch[dst+gp.x*in4+tid] = saturate(z * 0.16666670143604279 + 0.5);
    }
}

void storeProjection(uint row, uint ch, uint image, float4 v, uint act) {
    if (row < pixels) {
        uint index = (image * pixels + row) * out4 + ch;
        if (act == 1) v = gelu(v);
        if (act == 2) {
            float4 r = scratch[residual + index];
            if (gates != 0) r *= scratch[gates + image * out4 + ch];
            v += r;
        }
        if (act == 3) v = hardSwish(v);
        scratch[dst + index] = v;
    }
}

// A uniform activation per dispatch lets the compiler remove unused
// gate and residual work from the inner loop. One group writes 8 channel
// vectors across 64 pixels, four original positions per thread.
void projectRows(uint3 gp, uint3 lane, uint act) {
    uint ch = gp.x * 8 + lane.x;
    uint p = gp.y * 64 + lane.y;
    if (ch >= out4 || p >= pixels) return;
    uint base = src + gp.z * pixels * in4;
    uint i0 = base + p * in4;
    uint i1 = base + min(p + 16, pixels-1) * in4;
    uint i2 = base + min(p + 32, pixels-1) * in4;
    uint i3 = base + min(p + 48, pixels-1) * in4;
    uint w = coeff + out4 + ch;
    float4 v0 = weights[coeff + ch], v1 = v0, v2 = v0, v3 = v0;
    for (uint k = 0; k < in4; k++, w += 4 * out4) {
        float4 a = weights[w], b = weights[w+out4], c = weights[w+2*out4], d = weights[w+3*out4];
        float4 x0 = scratch[i0 + k], x1 = scratch[i1 + k], x2 = scratch[i2 + k], x3 = scratch[i3 + k];
        if (gates != 0 && act == 1) {
            float4 gain = scratch[gates + gp.z * in4 + k];
            x0 *= gain; x1 *= gain; x2 *= gain; x3 *= gain;
        }
        accumulate4(x0, a,b,c,d, v0);
        accumulate4(x1, a,b,c,d, v1);
        accumulate4(x2, a,b,c,d, v2);
        accumulate4(x3, a,b,c,d, v3);
    }
    storeProjection(p, ch, gp.z, v0, act);
    storeProjection(p+16, ch, gp.z, v1, act);
    storeProjection(p+32, ch, gp.z, v2, act);
    storeProjection(p+48, ch, gp.z, v3, act);
}

[numthreads(8,16,1)]
void project(uint3 gp:SV_GroupID, uint3 lane:SV_GroupThreadID) {
    if (mode == 0) projectRows(gp, lane, 0);
    else if (mode == 1) projectRows(gp, lane, 1);
    else projectRows(gp, lane, 2);
}

// Average commutes with the final linear projection and its residual.
// Reduce the hidden channels and skip channels together. The last unpaired
// feature of an odd width is unused, exactly like the original 3x2 pool.
[numthreads(128,1,1)]
void pool(uint3 id:SV_DispatchThreadID) {
    uint span = outW * 120;
    if (id.x >= span) return;
    bool skip = id.x >= outW * 80;
    uint channels = skip ? 40 : 80;
    uint offset = skip ? id.x - outW * 80 : id.x;
    uint x = offset / channels;
    uint row = inW * channels;
    uint a = (skip ? residual : src) + id.y * row * 3 + x * channels + offset;
    float4 v = 0;
    [unroll] for (uint y = 0; y < 3; y++) {
        v += scratch[a + y * row] + scratch[a + y * row + channels];
    }
    scratch[(skip ? extra : dst) + id.y * outW * channels + offset] = v / 6.0;
}

[numthreads(128,1,1)]
void sequence(uint3 id:SV_DispatchThreadID) {
    if (id.x >= outW * 40) return;
    uint x = id.x / 40, ch = id.x % 40;
    uint pos = id.y * outW * 40 + id.x;
    float4 v = weights[coeff + ch];
    [unroll] for (uint dx = 0; dx < 5; dx++) {
        if (x + dx - 2 < inW) {
            v = mad(scratch[src + pos + (dx - 2)*40], weights[coeff+(dx+1)*40+ch], v);
        }
    }
    scratch[dst + pos] = hardSwish(v);
}

// Reduce each block of 128 labels to one (score, label) pair per time step.
// Ties across blocks and within the SIMD lanes keep the first label.
groupshared uint4 labels[128];
void choose4(float4 v, uint offset, out float best, out uint label) {
    best = max(max(v.x, v.y), max(v.z, v.w));
    label = offset + (v.x == best ? 0u : (v.y == best ? 1u : (v.z == best ? 2u : 3u)));
}
[numthreads(32,4,1)]
void classify(uint3 gp:SV_GroupID, uint3 lane:SV_GroupThreadID, uint tid:SV_GroupIndex) {
    uint ch = gp.x * 32 + lane.x;
    uint p = gp.y * 16 + lane.y;
    float4 scores = -3.402823466e+38F;
    uint4 ids = 0xffffffffu;
    if (ch < 1727 && p < pixels) {
        uint a0 = src + p * 20;
        uint a1 = src + min(p + 4, pixels-1) * 20;
        uint a2 = src + min(p + 8, pixels-1) * 20;
        uint a3 = src + min(p + 12, pixels-1) * 20;
        uint w = coeff + 1727 + ch;
        float4 v0 = weights[coeff + ch], v1 = v0, v2 = v0, v3 = v0;
        [unroll] for (uint k = 0; k < 20; k++, w += 4*1727) {
            float4 a = weights[w], b = weights[w+1727], c = weights[w+3454], d = weights[w+5181];
            accumulate4(scratch[a0 + k], a,b,c,d, v0);
            accumulate4(scratch[a1 + k], a,b,c,d, v1);
            accumulate4(scratch[a2 + k], a,b,c,d, v2);
            accumulate4(scratch[a3 + k], a,b,c,d, v3);
        }
        choose4(v0, ch*4, scores.x, ids.x);
        choose4(v1, ch*4, scores.y, ids.y);
        choose4(v2, ch*4, scores.z, ids.z);
        choose4(v3, ch*4, scores.w, ids.w);
    }
    partial[tid] = scores;
    labels[tid] = ids;
    GroupMemoryBarrierWithGroupSync();
    [unroll] for (uint size = 16; size > 0; size >>= 1) {
        if (lane.x < size) {
            float4 a = partial[tid], b = partial[tid+size];
            uint4 i = labels[tid], j = labels[tid+size];
            labels[tid] = (a == b) ? min(i,j) : ((a > b) ? i : j);
            partial[tid] = max(a,b);
        }
        GroupMemoryBarrierWithGroupSync();
    }
    if (lane.x == 0) {
        [unroll] for (uint i = 0; i < 4; i++) {
            if (p + i*4 < pixels) {
                scratch[dst + (p + i*4) * 54 + gp.x] = float4(partial[tid][i], (float)labels[tid][i], 0, 0);
            }
        }
    }
}

[numthreads(64,2,1)]
void pick(uint3 gp:SV_GroupID, uint3 lane:SV_GroupThreadID, uint tid:SV_GroupIndex) {
    uint row = gp.x*2+lane.y;
    float2 value = float2(-3.402823466e+38F, 6906.0);
    if (lane.x<54 && row<pixels) value = scratch[src+row*54+lane.x].xy;
    partial[tid] = float4(value,0,0);
    GroupMemoryBarrierWithGroupSync();
    [unroll] for(uint d=32;d>0;d>>=1) {
        if (lane.x<d) {
            float2 a=partial[tid].xy,b=partial[tid+d].xy;
            if (a.x < b.x || (a.x==b.x && a.y>b.y)) partial[tid] = float4(b,0,0);
        }
        GroupMemoryBarrierWithGroupSync();
    }
    if (lane.x == 0 && row < pixels) {
        float2 best = partial[tid].xy;
        tokens[dst+row] = (isfinite(best.x) && best.y < 6906) ? (uint)best.y : 0xffffffffu;
    }
}

// After pooling only a few rows remain. Eight sets of threads process
// disjoint input-channel slices for each 16x32 tile. This keeps these
// short projections parallel without materializing an extra tensor.
groupshared float4 fragments[1024];
[numthreads(8,4,8)]
void partialProject(uint3 gp:SV_GroupID, uint3 lane:SV_GroupThreadID, uint tid:SV_GroupIndex) {
    uint ch = gp.x * 8 + lane.x;
    uint p = gp.y * 16 + lane.y;
    uint base = src + gp.z * pixels * in4;
    float4 v[4];
    [unroll] for (uint t=0;t<4;t++) v[t] = 0;
    if (ch<out4 && p<pixels) {
        uint w = coeff + out4 + ch + lane.z * (4 * out4);
        [loop] for (uint k = lane.z; k < in4; k+=8, w += 32 * out4) {
            float4 a = weights[w], b = weights[w+out4], c = weights[w+2*out4], d = weights[w+3*out4];
            [unroll] for (uint t=0;t<4;t++) {
                float4 x = scratch[base+min(p+t*4,pixels-1)*in4+k];
                accumulate4(x, a,b,c,d, v[t]);
            }
        }
    }
    [unroll] for (uint t=0;t<4;t++) fragments[t*256+tid] = v[t];
    GroupMemoryBarrierWithGroupSync();
    uint row = p + lane.z * 4;
    if (lane.z < 4 && ch < out4 && row < pixels) {
        uint ix = lane.z * 256 + tid % 32;
        float4 result = weights[coeff + ch];
        [unroll] for (uint i = 0; i < 8; i++) result += fragments[ix + i*32];
        storeProjection(row, ch, gp.z, result, mode);
    }
}
