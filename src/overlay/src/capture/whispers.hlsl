// One group per translation and border height. Only the bottom strip is bound.
Texture2D<float4> strip : register(t0);
Texture2D<float4> border : register(t1);
Texture2D<float4> skull : register(t2);
SamplerState linearClamp : register(s0);
RWTexture2D<uint> result : register(u0);

groupshared float4 sumsA[64], sumsB[64], products[64];

// Masked RGB correlation, subtracting the mean of each channel separately.
float correlation(uint lane, bool icon, int2 origin, int2 size, uint step, float2 shift) {
    float4 a = 0, b = 0, ab = 0;
    for (uint i = lane * step; i < uint(size.x * size.y); i += 64 * step) {
        int2 p = int2(i % uint(size.x), i / uint(size.x));
        float2 uv = (p + 0.5 - shift) / size;
        float4 t = icon ? skull.SampleLevel(linearClamp, uv, 0)
                        : border.SampleLevel(linearClamp, uv, 0);
        if (t.a > 210.0 / 255) {
            float3 v = strip[origin + p].rgb;
            a += float4(t.rgb, dot(t.rgb,t.rgb));
            b += float4(v, dot(v,v));
            ab.xy += float2(dot(t.rgb,v), 1);
        }
    }
    sumsA[lane] = a;
    sumsB[lane] = b;
    products[lane] = ab;
    GroupMemoryBarrierWithGroupSync();
    [unroll] for (uint n = 32; n > 0; n >>= 1) {
        if (lane < n) {
            sumsA[lane] += sumsA[lane + n];
            sumsB[lane] += sumsB[lane + n];
            products[lane] += products[lane + n];
        }
        GroupMemoryBarrierWithGroupSync();
    }
    a = sumsA[0];
    b = sumsB[0];
    ab = products[0];
    GroupMemoryBarrierWithGroupSync();
    float count = max(ab.y, 1);
    float aa = a.w - dot(a.rgb,a.rgb)/count;
    float bb = b.w - dot(b.rgb,b.rgb)/count;
    return min(aa,bb) > 0.0001 ? (ab.x-dot(a.rgb,b.rgb)/count)*rsqrt(aa*bb) : 0;
}

float column(int2 pos, int2 size, int x, float ratio) {
    int top = round(size.y * .36), bottom = round(size.y * .65);
    float lo = x * ratio, hi = lo + ratio;
    float sum = 0;
    for (int i = floor(lo); i < hi; ++i) {
        float weight = min(hi,i+1) - max(lo,i);
        for (int y = top; y < bottom; ++y)
            sum += strip[pos + int2(i,y)].g * weight;
    }
    return sum * 255 / (ratio * (bottom-top));
}

groupshared uint dividers;
[numthreads(64,1,1)]
void main(uint3 group : SV_GroupID, uint lane : SV_GroupIndex) {
    uint h, rows;
    strip.GetDimensions(h,rows);
    float scale = h / 1351.0;
    int2 center = int2(h/2, int(rows)-int(h)) + int2(group.xy) - int2(24,12);
    int2 pos = center + int2(round(float2(-35,1229)*scale));
    int2 size = int2(round(float2(338,33)*scale)) + int2(0,int(group.z)-1);

    // Sparse rejection only. Both templates must pass dense verification.
    if (correlation(lane,false,pos,size,max(1u,uint(size.x*size.y)/256u),0) < .55) return;
    if (correlation(lane,false,pos,size,1,0) <= .80) return;
    if (lane == 0) dividers = 0;
    GroupMemoryBarrierWithGroupSync();
    // Seven columns per separator. Ten cells require all nine peaks.
    if (lane < 63) {
        int index = lane / 7;
        int width = size.x > 400 ? 338 : size.x;
        float ratio = float(size.x)/width;
        int x = int(round((.5 + (index-4)*.0966)*width)) + int(lane%7)-3;
        float l = column(pos,size,x-1,ratio);
        float v = column(pos,size,x,ratio);
        float r = column(pos,size,x+1,ratio);
        if (v > max(l,r) && 2*v-l-r > 12) InterlockedOr(dividers,1u << index);
    }
    GroupMemoryBarrierWithGroupSync();
    if (dividers != 511) return;

    int2 icon = center + int2(round(float2(320,1217)*scale));
    int side = round(56*scale);
    // Raster rounding can move the icon by one pixel relative to the frame.
    [loop] for (uint i = 0; i < 9; ++i) {
        uint k = (i+4)%9;
        int2 p = icon + int2(k%3,k/3)-1;
        [loop] for (uint j = 0; j < 4; ++j) {
            if (correlation(lane,true,p,side,1,float2(j%2,j/2)*.5) > .80) {
                if (lane == 0) InterlockedOr(result[uint2(0,0)],1);
                return;
            }
        }
    }
}
