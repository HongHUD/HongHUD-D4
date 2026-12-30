// Necessary conditions for the global ItemTooltipTemplate search. The CPU
// still owns the banner, power-label, exact crop and all OCR decisions.
Texture2D<float4> frame : register(t0);
cbuffer Layout : register(b0) { uint2 size; uint2 origin; };
RWStructuredBuffer<uint> result : register(u0);
RWStructuredBuffer<uint> scratch : register(u3);
// Probe parameters shared with the scalar detector via b2.
cbuffer CardLayout : register(b2) {
    uint cols, rows, minSpan, maxGap;
    uint minWidth, maxWidth, spanStride, header;
};

uint3 sampleColor(uint x, uint y) {
    uint2 scaled = uint2(x,y) * 4;
    uint2 a = (scaled + 1) * size / (4 * uint2(cols,rows)) + origin;
    uint2 b = (scaled + 3) * size / (4 * uint2(cols,rows)) + origin;
    uint3 sum = (uint3)round(frame[a].rgb * 255) + (uint3)round(frame[b].rgb * 255)
              + (uint3)round(frame[uint2(a.x,b.y)].rgb * 255)
              + (uint3)round(frame[uint2(b.x,a.y)].rgb * 255);
    return sum >> 2;
}

// Share both neighbors in a row. Keep green and the chromatic gradient in
// integer units identical to mean_bgr and CardLocator::locate::<true>.
groupshared uint3 rowColors[8][34];
[numthreads(32,8,1)]
void cardSamples(uint3 id:SV_DispatchThreadID,uint3 tid:SV_GroupThreadID) {
    uint x=id.x,y=id.y;
    rowColors[tid.y][tid.x+1]=sampleColor(min(x,cols-1),y);
    if(tid.x==0) rowColors[tid.y][0]=sampleColor(x>0 ? x-1 : 0,y);
    if(tid.x==31) rowColors[tid.y][33]=sampleColor(min(x+1,cols-1),y);
    GroupMemoryBarrierWithGroupSync();
    if(x>=cols) return;
    int3 d=abs(int3(rowColors[tid.y][tid.x])-int3(rowColors[tid.y][tid.x+2]));
    scratch[y*cols+x]=(rowColors[tid.y][tid.x+1].g << 8) | max(d.x,max(d.y,d.z));
}

uint railBase(uint x) { return cols*rows+x*spanStride; }
uint edgeAt(uint x,uint y){return scratch[y*cols+x]&255;}
uint grayAt(uint x,uint y){return scratch[y*cols+x]>>8;}
// Exactly the same run termination and density test as find_borders. Every
// accepted run consumes minSpan rows, so rows/minSpan slots are sufficient.
[numthreads(64,1,1)]
void cardRails(uint3 id:SV_DispatchThreadID) {
    uint x=id.x;
    if(x>=cols)return;
    uint base=railBase(x), n=0, first=0, last=0, hits=0;
    [loop] for(uint y=0;y<rows;y++) {
        if(edgeAt(x,y)<15) continue;
        if(hits>0 && y>last+maxGap+1){
            uint span=last+1-first;
            if(span>=minSpan && hits*5>=span*3) scratch[base+(++n)]=first|((last+1)<<16);
            hits=0;
        }
        if(hits==0) first=y;
        last=y; hits++;
    }
    uint span=last+1-first;
    if(span>=minSpan && hits*5>=span*3) scratch[base+(++n)]=first|((last+1)<<16);
    scratch[base]=n;
}

bool possible(uint l,uint r,uint a,uint b){
    uint2 left=uint2(a&65535,a>>16),right=uint2(b&65535,b>>16);
    uint top=max(left.x,right.x), bottom=min(left.y,right.y);
    if(bottom<top+140*rows/1152 || any(abs(int2(left)-int2(right))>35))return false;
    uint sum=0;
    [loop] for(uint y=top;y<bottom;y++) sum+=min(70u,min(edgeAt(l,y),edgeAt(r,y)));
    if(sum*100<2750*(bottom-top))return false;
    uint dark=0,total=0;
    [loop] for(uint y=top;y<bottom;y+=6){
        [loop] for(uint x=l+6;x<r-6;x+=7){dark+=grayAt(x,y)<103;total++;}
    }
    return total!=0 && dark*10>=total*7;
}

[numthreads(64,1,1)]
void cardPairs(uint3 id:SV_DispatchThreadID){
    uint l=id.x+1,r=l+minWidth+id.y;
    if(l==1 && id.y==0)result[header]=0x43415244;
    if(r>=cols-1 || r>l+maxWidth)return;
    uint x=railBase(l),y=railBase(r);
    uint nl=scratch[x],nr=scratch[y];
    [loop] for(uint i=1;i<=nl;i++){
        [loop] for(uint j=1;j<=nr;j++){
            if(possible(l,r,scratch[x+i],scratch[y+j])){
                InterlockedOr(result[header+1],1);
                return;
            }
        }
    }
}
