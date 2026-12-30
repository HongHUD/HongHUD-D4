// Scene-specific GPU work reuses the current WGC SRV and client origin.
// Jobs are opportunistic. Only the CPU's current-page policy can authorize ink.
Texture2D<float4> image : register(t0);
StructuredBuffer<uint> data : register(t4);
RWStructuredBuffer<uint> result : register(u6);
RWStructuredBuffer<uint> work : register(u7);
cbuffer Client : register(b0) { int2 clientSize; int2 origin; };
cbuffer Panel : register(b1) {
    uint4 region;    // client-space rectangle
    uint4 layout;    // sampling width/height, stride, full-page flag
    uint4 level;     // pyramid level width/height, window stride, result offset
    uint4 storage;   // level offset, tile offset, tiles X, tiles Y
};
int3 rgb(int2 xy) { return int3(round(image[origin + xy].rgb * 255.0)); }

// One lane owns each row/column and folds in the same order as the scalar
// implementation. The lookup table preserves the CPU's exact f32 rounding.
[numthreads(64,1,1)]
void panelParagon(uint id:SV_DispatchThreadID) {
    bool column = id < layout.x;
    if (id >= layout.x + layout.y) return;
    uint count = column ? layout.y : layout.x;
    precise float sum = 0;
    [loop] for (uint k=0; k<count; k++) {
        uint2 p = region.xy + layout.z * (column ? uint2(id,k) : uint2(k,id-layout.x));
        if (layout.w != 0 && p.x >= level.x && p.y < level.y) continue;
        int3 c = rgb(p);
        sum += asfloat(data[min(c.r,max(c.g,c.b)) + c.g + c.b]);
    }
    result[id] = asuint(sum);
}

// Identical right-relative pixel centers to Mouse::pos, including floor for
// negative offsets. The two layouts and both dimming gains are independent.
int planLight(int2 xy, int shift) {
    int2 v = (2 * (xy + int2(shift-2048,0)) + 1) * clientSize.y;
    int2 p = int2(clientSize.x - (-v.x+2303)/2304, v.y/2304);
    int3 c = rgb(p);
    return (c.r + 2*c.g + c.b) / 4;
}
void storeAnchor(uint section, int x, int y, int strength) {
    uint index;
    InterlockedAdd(result[section], 1, index);
    if (index < layout.x) result[4 + section*layout.x + index] =
        (uint(strength)<<21) | (uint(x)<<10) | uint(y);
}
[numthreads(16,8,1)]
void panelWarplan(uint3 id:SV_DispatchThreadID) {
    int y = 300 + int(id.y);
    int x = 1365 + (y%3) + 3*int(id.x);
    if (x >= 2019 || y >= 927) return;
    int2 votes = 0, strength = 0;
    int shift = 5 * int(id.z);
    [loop] for (uint k=0; k<16; k++) {
        int2 a = asint(uint2(data[4*k],data[4*k+1]));
        int2 b = asint(uint2(data[4*k+2],data[4*k+3]));
        int delta = planLight(int2(x,y)+b,shift) - planLight(int2(x,y)+a,shift);
        int2 contrast = int2(delta,2*delta);
        votes += int2(contrast >= 12);
        strength += clamp(contrast,-35,35);
        if (k==3 || k==7) {
            int required = (k==3 ? 2 : 4);
            if (votes.y < required) return;
            if (votes.x < required) votes.x = -16;
        }
    }
    if (votes.x >= 10 && strength.x >= 190) storeAnchor(id.z*2,x,y,strength.x);
    if (votes.y >= 10 && strength.y >= 190) storeAnchor(id.z*2+1,x,y,strength.y);
}

uint weighted(uint2 p) {
    int3 c = rgb(region.xy+p);
    return 77*c.r + 150*c.g + 29*c.b;
}
[numthreads(16,16,1)]
void panelGray(uint3 id:SV_DispatchThreadID) {
    if (any(id.xy >= layout.xy)) return;
    precise float2 ratio = asfloat(layout.zw);
    uint2 a = uint2((float2(id.xy)+0.25)*ratio);
    uint2 b = uint2((float2(id.xy)+0.75)*ratio);
    work[id.y*layout.x+id.x] = (weighted(a) + weighted(b) + weighted(uint2(a.x,b.y)) + weighted(uint2(b.x,a.y)))>>10;
}
[numthreads(16,16,1)]
void panelResize(uint3 id:SV_DispatchThreadID) {
    if (any(id.xy >= level.xy)) return;
    precise float2 ratio = asfloat(layout.zw);
    precise float value;
    if (all(ratio>=1.5)) {
        uint2 a = uint2(float2(id.xy)*ratio);
        uint2 b = max(a+1,min(layout.xy,uint2(ceil(float2(id.xy+1)*ratio))));
        uint sum = 0;
        [loop] for (uint y=a.y; y<b.y; ++y) {
            [loop] for (uint x=a.x; x<b.x; ++x) sum += work[y*layout.x+x];
        }
        value = float(sum) / float((b.x-a.x)*(b.y-a.y));
    } else {
        precise float2 v = clamp((float2(id.xy)+0.5)*ratio-0.5,0.0,float2(layout.xy-1));
        uint2 a = uint2(v), b = min(a+1,layout.xy-1);
        precise float2 t = v-float2(a);
        uint i=a.y*layout.x,j=b.y*layout.x;
        precise float t0 = float(work[i+a.x]) + (float(work[i+b.x])-float(work[i+a.x]))*t.x;
        precise float t1 = float(work[j+a.x]) + (float(work[j+b.x])-float(work[j+a.x]))*t.x;
        value = t0 + (t1-t0)*t.y;
    }
    work[storage.x + id.y*level.x+id.x] = asuint(value);
}
// The image pyramid and all tile winners stay in device memory. This stage
// finds one peak per 16x16 search tile for each 16x16 hub template.
groupshared float tile[46*46];
groupshared float scores[256];
groupshared uint locations[256];
void reducePeak(uint lane) {
    [unroll] for (uint block=128;block>=1;block>>=1) {
        GroupMemoryBarrierWithGroupSync();
        if (lane < block) {
            float next = scores[lane+block];
            if (next > scores[lane] || (next==scores[lane] && locations[lane+block]<locations[lane])) {
                scores[lane]=next;
                locations[lane]=locations[lane+block];
            }
        }
    }
    GroupMemoryBarrierWithGroupSync();
}
float correlation(float sum, float sq, float dotProduct, uint base) {
    float variance = sq-sum*sum/256.0;
    return variance>=1600 ? dotProduct/(sqrt(variance)*asfloat(data[base+256])) : -1;
}
[numthreads(16,16,1)]
void panelSkills(uint3 id:SV_DispatchThreadID,uint3 group:SV_GroupID,uint3 local:SV_GroupThreadID,uint lane:SV_GroupIndex) {
    uint span = 16 + 15*level.z;
    uint2 start = 16*group.xy*level.z;
    for (uint i=lane;i<span*span;i+=256) {
        uint2 pt=start+uint2(i%span,i/span);
        tile[i]=all(pt<level.xy) ? asfloat(work[storage.x + pt.y*level.x+pt.x]) : 0;
    }
    GroupMemoryBarrierWithGroupSync();
    uint2 pt=id.xy*level.z;
    float score=-1;
    if(all(pt+16<=level.xy)) {
        uint base=group.z*257;
        precise float dotProduct=0, sum=0, sq=0;
        [loop] for(uint j=0;j<16;j++) {
            uint begin=(local.y*level.z+j)*span+local.x*level.z;
            [unroll] for(uint i=0;i<16;i++) {
                float f=tile[begin+i];
                dotProduct += f*asfloat(data[base+j*16+i]);
                sum+=f; sq+=f*f;
            }
        }
        score=correlation(sum,sq,dotProduct,base);
    }
    scores[lane]=score;
    locations[lane]=pt.y*level.x+pt.x;
    reducePeak(lane);
    if(lane==0){
        uint offset=storage.y+2*((group.z*storage.w+group.y)*storage.z+group.x);
        work[offset]=asuint(scores[0]);
        work[offset+1]=locations[0];
    }
}
// Resolve ties in top-to-bottom, left-to-right order before applying exactly
// the eight immediate neighbor checks used by the CPU coarse matcher.
[numthreads(256,1,1)]
void panelPeaks(uint3 group:SV_GroupID,uint lane:SV_GroupIndex) {
    uint count=storage.z*storage.w;
    float best=-1;
    uint pos=0;
    for(uint i=lane;i<count;i+=256){
        uint offset=storage.y+2*(group.x*count+i);
        float score=asfloat(work[offset]);
        uint at=work[offset+1];
        if(score>best || (score==best && at<pos)){best=score;pos=at;}
    }
    scores[lane]=best;locations[lane]=pos;
    reducePeak(lane);
    if(lane==0){
        best=scores[0];pos=locations[0];
        uint base=group.x*257;
        if(level.z==2 && best>0.25){
            int2 center=int2(pos%level.x,pos/level.x);
            [loop] for(int dy=-1;dy<=1;dy++){
                [loop] for(int dx=-1;dx<=1;dx++){
                    int2 p=center+int2(dx,dy);
                    if((dx==0&&dy==0)||any(p<0)||any(p+16>int2(level.xy))) continue;
                    precise float dotProduct=0, sum=0, sq=0;
                    uint at=p.y*level.x+p.x;
                    [loop] for(uint j=0;j<16;j++) {
                        [unroll] for(uint i=0;i<16;i++) {
                            float f=asfloat(work[storage.x+at+j*level.x+i]);
                            dotProduct+=f*asfloat(data[base+j*16+i]);
                            sum+=f;sq+=f*f;
                        }
                    }
                    float score=correlation(sum,sq,dotProduct,base);
                    if(score>best){best=score;pos=at;}
                }
            }
        }
        result[level.w+group.x*2]=asuint(best);
        result[level.w+group.x*2+1]=pos;
    }
}
