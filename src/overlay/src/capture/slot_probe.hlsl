// On demand. Use the current client SRV and Layout b0 from vision.hlsl.
// u2: count, then up to 32 records (two packed corners + four scores per scale).
Texture2D<float4> frame : register(t0);
StructuredBuffer<uint> corners : register(t3);
RWStructuredBuffer<uint> slots : register(u2);
cbuffer Layout : register(b0) { int2 size; int2 origin; };
float white(int2 p) {
    float3 c = frame[origin+p].rgb;
    return min(c.x,min(c.y,c.z));
}
bool lit(int2 p) { return white(p) > 168.5/255; }
int2 unpack(uint p) { return int2(p&65535,p>>16); }
uint pack(int2 p) { return uint(p.x) | (uint(p.y)<<16); }

// A socket or a cosmetic can interrupt the upper edge. Start at the base
// and measure the two upright rails, allowing narrow gaps and uneven ends.
int rail(int2 p, int limit, int radius) {
    int last = 0;
    [loop] for(int d=1; d<=limit && d-last<=radius+1; d++) {
        [loop] for(int i=-radius; i<=radius; i++) {
            if(lit(p+int2(i,-d))) { last=d; break; }
        }
    }
    return last;
}
[numthreads(32,8,1)]
void slotEdges(uint3 id:SV_DispatchThreadID) {
    // Each run of length >= lo contains the last pixel of a 16px block. Test
    // that pixel first, then recover the exact start within its block.
    int2 p=int2(id.x*16+15,id.y);
    int lo=size.y*36/1000, hi=size.y*95/1000;
    int radius=max(2,(size.y+240)/480);
    if(p.x+16>=size.x || p.y<size.y*54/1000 || p.y>=size.y) return;
    if(!lit(p) || !lit(p+int2(16,0))) return;
    [loop] for(int step=0;step<15;step++){
        if(!lit(p-int2(1,0))) break;
        p.x--;
    }
    if(p.x<radius || p.x+lo+radius>=size.x || lit(p-int2(1,0))) return;
    if(!lit(p+int2(lo/2,0)) || !lit(p+int2(lo-1,0))) return;
    // A broad bright patch is not the underside of a rim.
    if(p.y+radius<size.y && lit(p+int2(lo/2,radius))) return;
    int w=1;
    [loop] while(w<=hi && p.x+w+radius<size.x && lit(p+int2(w,0))) w++;
    if(w<lo || w>hi || p.x+w+radius>=size.x) return;
    int2 q=p+int2(w-1,0);
    int limit=min(p.y,size.y*115/1000);
    int l=rail(p,limit,radius);
    if(l<w) return;
    int r=rail(q,limit,radius);
    if(r<w) return;
    // Ornaments can extend one upright above the other. Prefer the first
    // supported crossbar, rather than the very top of the ornament.
    int h=0;
    [loop] for(int d=max(l,r);d>=max(w,min(l,r)-radius);d--) {
        int votes=0;
        [unroll] for(int j=1;j<=9;j++) votes+=lit(p+int2(j*w/10,-d));
        if(votes>=4){h=d+1;break;}
    }
    // A socket ornament can cover the top bar. Only nominate an open rim
    // when both rails end together, before the search limit. All four corner
    // templates must still agree at a common scale.
    if(h==0 && max(l,r)<limit && abs(l-r)<=radius) h=max(l,r)+1;
    if(h<size.y*54/1000 || 100*w<53*h || 100*w>83*h) return;
    uint i;
    InterlockedAdd(slots[0],1,i);
    if(i>=32) return;
    slots[1+14*i]=pack(int2(p.x,p.y-h+1));
    slots[2+14*i]=pack(q);
}

// One group per candidate, corner and scale. The client stretches the sides
// independently. Correlate each corner against the native 64x64 tile, never
// resize the source. Use the same scale for all four corners of a slot.
groupshared uint peak;
[numthreads(8,8,1)]
void slotCorners(uint3 gid:SV_GroupID,uint3 tid:SV_GroupThreadID,uint lane:SV_GroupIndex) {
    if(lane==0) peak=0;
    GroupMemoryBarrierWithGroupSync();
    uint start=1+14*gid.x;
    uint k=gid.y%4;
    int2 a=unpack(slots[start]),b=unpack(slots[start+1]);
    bool right=k==1||k==2, bottom=k>=2;
    float scale=(size.y/1200.)*.6*(.8+.2*(gid.y/4));
    int side=int(round(64*scale));
    // Locate the bright extent inside the tile, independently of its glow.
    int2 inset=unpack(corners[k]);
    int2 anchor=int2(right?b.x:a.x,bottom?b.y:a.y);
    int2 tile=anchor-int2(round((float2(inset)+.5)*scale-.5))+int2(tid.xy)-4;
    if(gid.x<slots[0] && all(tile>=0) && all(tile+side<=size)) {
        float u=0,v=0,uu=0,vv=0,uv=0;
        [loop] for(int y=0;y<16;y++) {
            [unroll] for(int x=0;x<16;x++) {
                uint cell=corners[4+k*256+16*y+x];
                float t=float(cell>>16)/255.;
                float s=white(tile+int2((int2(cell&255,(cell>>8)&255)*2+1)*side/128));
                u+=s;v+=t;uu+=s*s;vv+=t*t;uv+=s*t;
            }
        }
        float den=(uu-u*u/256)*(vv-v*v/256);
        if(den>0) InterlockedMax(peak,uint(round(saturate((uv-u*v/256)*rsqrt(den))*1000)));
    }
    GroupMemoryBarrierWithGroupSync();
    if(lane==0) slots[start+2+gid.y]=peak;
}
