// One client-space input. Each entry consumes only earlier dispatches.
// result: red area bits, selection bits, coarse crest, refined crest,
// modal mask, HUD candidate, then six rail flags and six icon winners.
Texture2D<float4> frame : register(t0);
StructuredBuffer<uint> art : register(t1);
StructuredBuffer<uint> icons : register(t2);
RWStructuredBuffer<uint> result : register(u0);
// Each (slot, sampling phase) owns its 256 samples and eight class winners.
RWStructuredBuffer<uint> previous : register(u1);
cbuffer Layout : register(b0) { int2 size; int2 origin; uint iconCount; uint promptOffset; uint iconStride; uint4 hints; };
int px(int x) { return (size.y*x+720)/1440; }
int2 unpackXY(uint xy) { return int2(xy&65535, xy>>16); }
int3 rgb(int2 p) { return int3(round(frame[origin+p].rgb*255)); }
int red(int2 p) { int3 v=rgb(p); return v.r-max(v.g,v.b); }
int mono(int2 p) { int3 v=rgb(p); return (77*v.r+150*v.g+29*v.b+128)>>8; }
float ncc(float n,float a,float b,float aa,float bb,float ab,float minVar) {
    float va=aa-a*a/n, vb=bb-b*b/n;
    return va>=minVar && va>0 && vb>0 ? (ab-a*b/n)*rsqrt(va*vb) : 0;
}

// 04. Search each inline prompt independently. A weak first pass skips
// unstructured background. Only the full correlation can publish a center.
[numthreads(32,4,1)]
void xboxPrompts(uint3 id:SV_DispatchThreadID) {
    uint zone=id.z, offset=promptOffset+4*zone;
    int2 radius=int2(art[offset+2],art[offset+3]);
    if(any(int2(id.xy)>2*radius)) return;
    int anchor=zone<6 ? size.x : size.x/2;
    int2 center=int2(anchor-int(art[offset]),art[offset+1])+int2(id.xy)-radius;
    // Cheap necessary condition for a pale keycap. Probe relative to each
    // candidate, never to a single expected UI position.
    int d=max(1,px(9)), outer=px(24);
    int2 margin=int2(outer,d);
    if(any(center-margin<0) || any(center+margin>=size)) return;
    uint light=0, dim=0;
    [unroll] for(int k=0;k<4;k++) {
        int2 side=int2((k&1)?1:-1,(k&2)?1:-1);
        int3 c=rgb(center+side*d);
        // Reject flat light scenery before the five scale searches.
        int background=rgb(center+side*margin).g;
        bool neutral=c.g-background>=24 && abs(c.r-c.g)<42 && abs(c.b-c.g)<48;
        light+=neutral && c.g>=80;
        // The inactive inventory can be shaded with both triggers intact.
        // Require local contrast and tighter chroma for that strip only.
        dim+=neutral && c.g>=2*background && abs(c.r-c.g)<16 && abs(c.b-c.g)<20;
    }
    if(light<2 && !((zone==2 || zone==3) && dim>=2)) return;
    uint glyph=(zone==0 || zone==1 || zone>=6 ? 0 : 2)+(zone&1);
    float best=0;
    [loop] for(uint variant=0;variant<5;variant++) {
        uint start=promptOffset+32+(5*glyph+variant)*129;
        int2 extent=unpackXY(art[start]);
        int2 p=center-extent/2;
        if(any(p<0)||any(p+extent>size)) continue;
        int a=0,b=0,aa=0,bb=0,ab=0;
        [loop] for(uint row=0;row<8;row++) {
            [unroll] for(uint j=0;j<16;j++) {
                uint cell=art[start+1+row*16+j];
                int2 xy=int2(cell&4095,(cell>>12)&4095);
                int v=int(round(frame[origin+p+xy].g*255)), t=int(cell>>24);
                a+=v;b+=t;aa+=v*v;bb+=t*t;ab+=v*t;
            }
            if(row==0 && ncc(16,a,b,aa,bb,ab,16*64)<.25) break;
            if(row==7) best=max(best,ncc(128,a,b,aa,bb,ab,128*64));
        }
    }
    if(best>=(light>=2 ? .72 : .85)) InterlockedMax(result[140+zone],
        (uint(round(saturate(best)*1000))<<18)|(id.y<<10)|id.x);
}

// 03.1 Broad red areas only schedule the real texture searches.
[numthreads(32,1,1)]
void redAreas(uint lane:SV_GroupIndex, uint3 gid:SV_GroupID) {
    if(size.x<size.y) return;
    bool play=gid.x!=0;
    int step=max(1,px(12));
    int x0=play ? size.x-px(650) : size.x/2-px(450);
    int x1=play ? size.x-px(100) : size.x/2+px(180);
    int y0=play ? size.y-px(365) : 0;
    int y1=play ? size.y-px(100) : px(150);
    int required=play?4:2;
    int y=y0+int(lane)*step;
    if(y+(required-1)*step>=y1) return;
    for(int j=0;j<required;++j) {
        int count=0;
        for(int x=x0;x<x1;x+=step) count+=red(int2(x,y+j*step))>=32;
        if(count<(play?9:5)) return;
    }
    InterlockedOr(result[0],1u<<gid.x);
}
int channel(int index,int2 p){
    int3 c=rgb(p);
    return index<2 ? c.g : (index==4 || index==5) ? max(0,c.b-2*c.r/5) : c.r;
}
float patchScore(int index,int2 p) {
    uint k=4*index, start=art[k], count=art[k+1];
    if(any(p<0)||any(p+int2(art[k+2],art[k+3])>size)) return 0;
    int contrast=0;
    [unroll] for(uint j=0;j<8;j+=2)
        contrast+=channel(index,p+unpackXY(art[start+j]))-channel(index,p+unpackXY(art[start+j+1]));
    if(contrast<6) return 0;
    int a=0,b=0,aa=0,bb=0,ab=0;
    [loop] for(uint i=0;i<count;++i){
        uint at=start+8+2*i;
        int v=channel(index,p+unpackXY(art[at])),t=art[at+1];
        a+=v;b+=t;aa+=v*v;bb+=t*t;ab+=v*t;
        if(i==23 && ncc(24,a,b,aa,bb,ab,150)<.35) return 0;
    }
    return ncc(count,a,b,aa,bb,ab,6.25*count);
}
float redness(int index,int2 p,uint count) {
    int sum=0;
    for(uint i=0;i<count;i++) sum+=red(p+unpackXY(art[art[index*4]+8+2*i]));
    return float(sum)/count;
}
bool pairMatch(int2 p,int index,int distance,int slack,float minimum,float mean){
    float a=patchScore(index,p);
    if(a<minimum) return false;
    for(int x=px(distance)-px(slack);x<=px(distance)+px(slack);x++){
        for(int y=-1;y<=1;y++){
            float b=patchScore(index+1,p+int2(x,y));
            if(b>=minimum && a+b>=2*mean) return true;
        }
    }
    return false;
}
bool selectedRow(int2 p){
    if(redness(8,p,8)<=16) return false;
    float full=max(patchScore(6,p),patchScore(7,p));
    bool strong=full>=.85 || patchScore(8,p)>=.84;
    if(!strong && (art[26]>=165 || full<.68)) return false;
    float2 best=0;
    // Horizontal texture separates hover/focus from the selected character.
    [loop] for(int j=0;j<9;j++){
        int2 pos=p+int2(j%3,j/3)-1;
        int xx=0;int2 norm=0,crossSum=0;
        for(uint i=0;i<art[37];i++){
            uint k=art[36]+4*i;
            int d=rgb(pos+unpackXY(art[k])).r-rgb(pos+unpackXY(art[k+1])).r;
            int2 t=int2(art[k+2],art[k+3]);
            xx+=d*d; norm+=t*t; crossSum+=d*t;
        }
        best=max(best,crossSum*rsqrt(max(1.,float(xx)*norm)));
    }
    return best.x>=(strong?.32:.48) && best.x>=best.y+.07;
}
[numthreads(16,8,1)]
void selection(uint3 id:SV_DispatchThreadID){
    if(result[0]!=3) return;
    if((result[1] & (id.z>=2 ? 12u : 1u<<id.z))) return;
    int w=size.x,h=size.y;
    int2 p=id.xy;
    bool ok=false;
    if(id.z==0){
        p+=int2(w/2-px(470),0);
        if(p.x>w/2+px(30)||p.y>px(96)) return;
        float detail=clamp(art[2]/15.,.5,1.);
        ok=pairMatch(p,0,148,8,.66,.70+.16*(detail-.5));
    } else if(id.z==1){
        p+=size-int2(px(710),px(385));
        if(p.x>w-px(465)||p.y>h-px(130)) return;
        if(pairMatch(p,2,368,6,.74,.82)) ok=redness(2,p,art[9])>12;
    } else if(id.z==2){
        p+=int2(w/2-px(170),h-px(492));
        if(p.x>w/2+px(113)||p.y>h-px(190)) return;
        ok=max(patchScore(4,p),patchScore(5,p))>=.78;
    } else {
        p+=int2(px(390),px(660));
        if(p.x>px(575)||p.y>h-px(220)) return;
        ok=selectedRow(p);
    }
    if(ok){
        InterlockedMax(result[108+id.z],(uint(p.y)<<16)|uint(p.x));
        InterlockedOr(result[1],1u<<id.z);
    }
}
// 03.2 The crest sets the search origin for all remaining modal elements.
// Only modal template cells use x:13, y:11 and luma:8. The size header
// and the other atlases keep their original formats.
int2 modalXY(uint cell) { return int2(cell&8191, (cell>>13)&2047); }
uint header(uint part,uint variant){return 48+5*(8*part+variant);}
int2 basePos(uint k){
    return int2((size.x-size.y*2/3)/2,0)+int2(art[k+2],art[k+3]);
}
struct Stats {
    float n,a,b,aa,bb,ab;
    void add(float x,float t){n++;a+=x;b+=t;aa+=x*x;bb+=t*t;ab+=x*t;}
    float score(){return ncc(n,a,b,aa,bb,ab,0);}
};
float modalScore(uint k,int2 p,uint step) {
    Stats s=(Stats)0;
    uint start=art[k],count=art[k+1];
    [loop] for(uint i=0;i<count;i+=step){
        uint cell=art[start+i];
        s.add(mono(p+modalXY(cell)),cell>>24);
    }
    return s.score();
}
// One group per offset. Keep the coarse 48-pixel rejection, then
// distribute all covered pixels (and individual glyphs) across the group.
groupshared float4 values[128];
groupshared float2 dots[128];
groupshared uint gate;
void saveStats(uint lane, Stats s) {
    values[lane]=float4(s.a,s.b,s.aa,s.bb);
    dots[lane]=float2(s.ab,s.n);
}
float scoreAt(uint i) {
    float4 v=values[i];float2 d=dots[i];
    return ncc(d.y,v.x,v.y,v.z,v.w,d.x,0);
}
void reduceStats(uint lane,uint stride) {
    GroupMemoryBarrierWithGroupSync();
    if(lane<stride){
        values[lane]+=values[lane+stride];
        dots[lane]+=dots[lane+stride];
    }
}
bool checkPatch(uint lane,uint k,int2 p,float threshold){
    uint start=art[k],count=art[k+1];
    if(!count || any(p<0) || any(p+unpackXY(art[start-1])>size)) return false;
    if(lane==0) gate=modalScore(k,p,max(1u,count/48))>=.40;
    GroupMemoryBarrierWithGroupSync();
    if(!gate) return false;
    Stats s=(Stats)0;
    [loop] for(uint i=lane;i<count;i+=128){
        uint cell=art[start+i];
        s.add(mono(p+modalXY(cell)),cell>>24);
    }
    saveStats(lane,s);
    [unroll] for(uint n=64;n>0;n>>=1) reduceStats(lane,n);
    GroupMemoryBarrierWithGroupSync();
    if(lane==0) gate=scoreAt(0)>=threshold;
    GroupMemoryBarrierWithGroupSync();
    return gate!=0;
}
uint rankPos(int2 offset) {
    int2 d=abs(offset);
    return 65536-(max(d.x,d.y)*1024+(offset.y+15)*32+offset.x+15);
}
int2 offsetOf(uint rank) {
    uint k=65536-rank;
    return int2(k%32,(k/32)%32)-15;
}
[numthreads(128,1,1)]
void crest(uint3 gid:SV_GroupID,uint lane:SV_GroupIndex){
    if(size.x<size.y*2/3) return;
    int2 delta=int2(gid.xy)-12;
    uint k=header(0,0);
    if(checkPatch(lane,k,basePos(k)+delta,.60) && lane==0)
        InterlockedMax(result[2],rankPos(delta));
}

[numthreads(128,1,1)]
void refine(uint3 gid:SV_GroupID,uint lane:SV_GroupIndex){
    uint k=header(0,gid.z);
    if(lane==0) gate=result[2];
    GroupMemoryBarrierWithGroupSync();
    uint coarse=gate;
    GroupMemoryBarrierWithGroupSync();
    if(!coarse || !art[k+1]) return;
    int2 delta=offsetOf(coarse)+int2(gid.xy)-3;
    if(checkPatch(lane,k,basePos(k)+delta,asfloat(art[k+4])) && lane==0)
        InterlockedMax(result[3],((8-gid.z)<<16)|rankPos(delta));
}

// Four lanes per ideograph. Test both half-pixel phases only if needed.
groupshared uint passed;
void checkLetters(uint lane,uint k,int2 p,uint count,uint part){
    uint table=art[k]+art[k+1], glyph=lane%32;
    if(lane==0) passed=0;
    GroupMemoryBarrierWithGroupSync();
    [unroll] for(int phase=0;phase<3;phase++){
        Stats s=(Stats)0;
        if(glyph<count){
            uint start=art[table+glyph],end=art[table+glyph+1];
            [loop] for(uint a=start+lane/32;a<end;a+=4){
                uint cell=art[a];
                int2 xy=modalXY(cell);
                int l=mono(p+xy);
                if(phase!=0) {
                    if((phase==1 && xy.x==0) || (phase==2 && p.x+xy.x+1>=size.x)) continue;
                    l+=mono(p+xy+int2(phase==1?-1:1,0));
                }
                s.add(l,cell>>24);
            }
        }
        saveStats(lane,s);
        reduceStats(lane,64);reduceStats(lane,32);
        GroupMemoryBarrierWithGroupSync();
        if(lane<count && scoreAt(lane)>=.65) InterlockedOr(passed,1u<<lane);
        GroupMemoryBarrierWithGroupSync();
        if(passed==((1u<<count)-1)){
            if(lane==0) InterlockedOr(result[4],1u<<part);
            return;
        }
        GroupMemoryBarrierWithGroupSync();
    }
}
[numthreads(128,1,1)]
void modal(uint3 gid:SV_GroupID,uint lane:SV_GroupIndex){
    uint part=gid.z/5+1,k=header(part,gid.z%5);
    if(lane==0) gate=result[3];
    GroupMemoryBarrierWithGroupSync();
    uint refined=gate;
    GroupMemoryBarrierWithGroupSync();
    if(!refined || !art[k+1]) return;
    int2 p=basePos(k)+offsetOf(refined&65535)+int2(gid.xy)-3;
    if(!checkPatch(lane,k,p,asfloat(art[k+4]))) return;
    if(part==4 || part==5) checkLetters(lane,k,p,part==4?7:18,part);
    else if(lane==0) InterlockedOr(result[4],1u<<part);
}

// 03.3. Look for the pair of sculptures as a rigid unit, then refine the
// individual masks for independent edge rounding. Displacements are pixels
// in this client, never saved as a hint for the next frame.
float scale(){return size.y/1152.;}
int nearest(float x){return int(floor(x+.5));}
int2 signedXY(uint xy){return int2(int(xy<<16)>>16,int(xy)>>16);}
static const uint poses=115, bottomScores=117, edgeScores=127, confirmedHud=131;
int2 anchor(uint layout){
    // PlayerLeft inherits the 390-unit SkillBarContainer inset. The two
    // ActionBar variants differ by 2 layout units in their bottom anchor.
    return layout==0 ? int2(size.x/2,size.y) :
        int2(nearest(598.*size.y/1200.),size.y+nearest(2.*size.y/1200.));
}
int2 barOrigin(uint layout){
    uint key=result[poses+layout];
    return anchor(layout)+int2(key&2047,(key>>11)&31)-int2(1024,16);
}
// One thread per translation. Uniformly subsample the same opaque art as
// the dense pass. Neither a coarse maximum nor a single side confirms a bar.
float sparsePart(int2 base,uint k){
    uint start=art[k],count=art[k+1];
    if(count<32) return 0;
    Stats s=(Stats)0;
    [loop] for(uint i=0;i<32;i++){
        uint at=start+2*((2*i+1)*count/64);
        int2 p=base+signedXY(art[at]);
        if(any(p<0)||any(p>=size)) return 0;
        s.add(mono(p),art[at+1]);
    }
    return saturate(s.score());
}
[numthreads(32,4,1)]
void locateBar(uint3 id:SV_DispatchThreadID){
    if(size.y<360 || size.x<size.y) return;
    int rx=clamp(px(10),6,24);
    int ry=clamp(px(6),4,15);
    int2 d=int2(id.xy)-int2(rx,ry);
    if(d.x>rx || d.y>ry) return;
    int2 base=anchor(id.z)+d;
    float a=sparsePart(base,id.z==0?464:520), b=sparsePart(base,id.z==0?472:528);
    uint key=(uint(round(min(a,b)*65535))<<16)|((d.y+16)<<11)|(d.x+1024);
    InterlockedMax(result[poses+id.z],key);
}

// The template mean and variance are constant over all translations.
// Accumulate only the three frame-dependent moments. Each lane uses
// integer products; conversion to float happens after the reduction.
groupshared int3 moments[32];
float densePart(uint lane, uint k, int2 base){
    uint start=art[k],count=art[k+1];
    int2 lo=base+signedXY(art[start-4]);
    int2 hi=base+signedXY(art[start-3]);
    bool inside=all(lo>=0)&&all(hi<=size);
    // One sample per lane for early rejection. A match still requires the
    // full mask. The first 32 lanes of the shared modal scratch space are free.
    if(k>=496 && k<512){
        uint at=start+2*((2*lane+1)*count/64);
        int2 p=base+signedXY(art[at]);
        Stats probe=(Stats)0;
        probe.add(mono(inside?p:clamp(p,0,size-1)),art[at+1]);
        saveStats(lane,probe);
        [unroll] for(uint step=16;step>0;step>>=1) reduceStats(lane,step);
        GroupMemoryBarrierWithGroupSync();
        if(lane==0) gate=inside && scoreAt(0)>=.30;
        GroupMemoryBarrierWithGroupSync();
        if(!gate) return 0;
    }
    int3 sum=0;
    [loop] for(uint i=lane;i<count;i+=32){
        uint at=start+2*i;
        int2 p=base+signedXY(art[at]);
        int l=mono(inside?p:clamp(p,0,size-1));
        sum+=int3(l,l*l,l*int(art[at+1]));
    }
    moments[lane]=sum;
    [unroll] for(uint n=16;n>0;n>>=1) {
        GroupMemoryBarrierWithGroupSync();
        if(lane<n) moments[lane]+=moments[lane+n];
    }
    GroupMemoryBarrierWithGroupSync();
    if(lane!=0 || !inside) return 0;
    int3 v=moments[0];
    return saturate(ncc(count,v.x,art[start-2],v.y,art[start-1],v.z,0));
}
[numthreads(32,1,1)]
void hudBottom(uint3 group:SV_GroupID,uint lane:SV_GroupIndex){
    if(size.y<360 || size.x<size.y) return;
    uint layout=group.z/4, part=group.y;
    // Only the demon is present on PlayerLeft. Verify it together with
    // the two differently sized globes, then require the skill stack.
    if(layout==1 && part==3) return;
    // No HUD without a recognizable pair of decorations. This gate never
    // suppresses the independent divider and skill-frame paths.
    if(lane==0) gate=result[poses+layout]>>16;
    GroupMemoryBarrierWithGroupSync();
    if(gate<uint(.32*65535)) return;
    uint k=(layout==0?448+8*part:512+8*min(part,3u))+2*(group.z%4);
    if(art[k+1]<24) return;
    int2 shift=int2(group.x%5,group.x/5)-2;
    float score=densePart(lane,k,barOrigin(layout)+shift);
    if(lane==0) InterlockedMax(result[bottomScores+layout*5+part],asuint(score));
}

[numthreads(128,1,1)]
void hudMap(uint3 group:SV_GroupID,uint lane:SV_GroupIndex){
    if(size.y<360 || size.x<size.y) return;
    uint edge=group.z,k=488+edge*2;
    uint base=art[k]+lane*(1+art[k+1]*2), count=art[base];
    int2 offset=int2(size.x,0)+int2(group.xy)-3;
    // Each lane samples one normal on the torn parchment. Compare the
    // shape of the edge, independent of local terrain brightness.
    Stats s=(Stats)0;
    for(uint i=0;i<count;i++){
        uint at=base+1+2*i;
        s.add(mono(offset+signedXY(art[at])),asfloat(art[at+1]));
    }
    float variance=max(0,s.aa-s.a*s.a/max(1.,s.n));
    float norm=max(12.,sqrt(variance));
    values[lane]=float4(variance/(norm*norm),s.bb,(s.ab-s.a*s.b/max(1.,s.n))/norm,0);
    [unroll] for(uint n=64;n>0;n>>=1){
        GroupMemoryBarrierWithGroupSync();
        if(lane<n) values[lane]+=values[lane+n];
    }
    GroupMemoryBarrierWithGroupSync();
    if(lane==0){
        float3 v=values[0].xyz;
        float score=saturate(v.z*rsqrt(max(1.,v.x*v.y)));
        InterlockedMax(result[edgeScores+edge],asuint(score));
    }
}
[numthreads(2,1,1)]
void hud(uint layout:SV_GroupIndex){
    uint start=bottomScores+5*layout;
    float health=max(asfloat(result[start]),asfloat(result[start+4]));
    float resource=asfloat(result[start+1]);
    float bar=asfloat(result[start+2]);
    if(layout==0) bar=min(bar,asfloat(result[start+3]));
    if(bar<.80) return;
    uint priority=2-layout;
    InterlockedMax(result[5],(uint(round(bar*65535))<<8)|priority);
    float4 m=float4(asfloat(result[edgeScores]),asfloat(result[edgeScores+1]),
                    asfloat(result[edgeScores+2]),asfloat(result[edgeScores+3]));
    float2 lo=min(m.xy,m.zw),hi=max(m.xy,m.zw);
    float median=(min(hi.x,hi.y)+max(lo.x,lo.y))*.5;
    if(health>=.70 && resource>=.70 && median>=.40){
        float quality=min(health,min(resource,bar));
        InterlockedMax(result[confirmedHud],(uint(round(quality*65535))<<8)|priority);
    }
}
int2 coarseOrigin(){
    uint rank=result[confirmedHud]!=0 ? result[confirmedHud] : result[5];
    return rank!=0 ? barOrigin(2-(rank&255)) : anchor(0);
}
// Five vertical dividers provide an independent measurement of the stack
// between the sculptures. Template_SkillSlotFraming extends its 10-unit
// separator 8 units past each slot's right edge. Its center therefore lies
// 0.5 units beyond the gap midpoint, plus the stack's 1-unit center inset.
[numthreads(32,1,1)]
void dividers(uint3 group:SV_GroupID,uint lane:SV_GroupIndex){
    if(size.y<540 || size.x<size.y) return;
    uint k=504+2*group.z;
    if(art[k+1]<24) return;
    int2 shift=int2(group.x%9,group.x/9)-int2(4,3);
    int dx=nearest(((int(group.y)-2)*70.+1.5)*size.y/1200.);
    int2 base=coarseOrigin()+int2(dx,0)+shift;
    float score=densePart(lane,k,base);
    if(lane==0 && score>=.72){
        uint key=(uint(round(score*65535))<<16)|rankPos(shift);
        InterlockedMax(result[132+group.y],key);
    }
}
// Choose the most strongly supported common translation. A tooltip can
// cover some separators. A single accidental vertical edge never moves a bar.
[numthreads(1,1,1)]
void alignBar(){
    int2 base=coarseOrigin(),best=0;
    uint layoutRank=result[confirmedHud]!=0 ? result[confirmedHud] : result[5];
    int2 seed=anchor(layoutRank!=0 ? 2-(layoutRank&255) : 0);
    uint support=0;
    [unroll] for(uint i=0;i<5;i++){
        uint candidate=result[132+i];
        int2 d=offsetOf(candidate&65535);
        uint count=0,exact=0;
        [unroll] for(uint j=0;j<5;j++){
            uint other=result[132+j];
            int2 distance=abs(d-offsetOf(other&65535));
            if(other!=0 && all(distance<=1)) count++;
            if(other!=0 && all(distance==0)) exact++;
        }
        // Tie break against the layout anchor, just like CPU fallback.
        // Coarse decoration offsets are search hints, not slot measurements.
        int2 delta=base+d-seed;
        uint radius=max(abs(delta.x),abs(delta.y));
        uint proximity=0xffffff-((radius<<12)|(uint(delta.y+32)<<6)|uint(delta.x+32));
        uint rank=(count<<28)|(exact<<24)|proximity;
        if(candidate!=0 && count>=3 && rank>support){support=rank;best=d;}
    }
    result[137]=base.x+best.x;
    result[138]=base.y+best.y;
    result[139]=support>>28;
}
int2 skillOrigin(){return int2(result[137],result[138]);}
float slotX(uint slot){
    // SkillStack: six 65-unit controls separated by 5 layout units.
    precise float x=skillOrigin().x+(float(slot)-2.5)*70.*size.y/1200.;
    return x;
}
// Opaque portions of the native 542698940 frame cover both rails. Test
// the stretched frame instead of looking for dark/light rows at specific
// resolutions. A partially covered bar may still have usable individual slots.
[numthreads(32,1,1)]
void rails(uint3 group:SV_GroupID,uint lane:SV_GroupIndex){
    if(size.y<540 || size.x<size.y) return;
    uint slot=group.y,k=496+group.z*2;
    if(art[k+1]<24) return;
    float x=slotX(slot);
    int2 base=int2(nearest(x),skillOrigin().y)+int2(group.x%5,group.x/5)-2;
    float score=densePart(lane,k,base);
    // Keep the winning actual rectangle for diagnostics in the same word:
    // confidence tier, normalized correlation, size variant and translation.
    // Three aligned separators can corroborate dim borders. These slots
    // still require two distinct powers before they can identify a hero.
    float minimum=result[139]>=3 ? .70 : .72;
    if(lane==0 && score>=minimum && x>=52*scale() && x+52*scale()<=size.x){
        uint tier=score>=.88 ? 2u : 1u;
        uint key=(tier<<30)|(uint(round(score*65535))<<14)|(group.z<<12)|(4095-group.x);
        InterlockedMax(result[6+slot],key);
    }
}
float gray(int2 p){return dot(rgb(p),float3(.299,.587,.114));}
groupshared uint visible,changed,winners[8];
groupshared float samples[256],squares[256],sums[256];
// Profile/layout switches are compile-time constants at each entry point.
// The shipping shader has neither counters nor a fallback table.
void matchSkills(uint3 gid,uint i,bool profile,bool baseline){
    uint slot=gid.x,variant=gid.y;
    if(i==0) visible=result[6+slot];
    GroupMemoryBarrierWithGroupSync();
    if(visible==0) return;
    precise float side=52*scale();
    int2 shift=variant==0 ? int2(0,0) : int2((variant-1)%3,(variant-1)/3)-1;
    precise float2 p=float2(slotX(slot),skillOrigin().y-79.5*scale())+shift*(side/52.)+
                     (float2(i%16,i/16)-7.5)*side/16.;
    int2 xy=int2(p);
    float v=gray(xy);
    if(variant==0){
        v=0;
        for(int j=-1;j<=1;j++) for(int k=-1;k<=1;k++) v+=gray(xy+int2(k,j));
        v/=9;
    }
    uint cache=264*(slot*10+variant);
    uint outputBase=12+slot*16+(variant==0?0:8);
    if(i==0) changed=0;
    if(i<8) winners[i]=0;
    GroupMemoryBarrierWithGroupSync();
    if(previous[cache+i]!=asuint(v)) InterlockedOr(changed,1);
    GroupMemoryBarrierWithGroupSync();
    if(!changed){
        if(profile && i==0) InterlockedAdd(result[148],1);
        if(i<8) InterlockedMax(result[outputBase+i],previous[cache+256+i]);
        return;
    }
    previous[cache+i]=asuint(v);
    if(i<8) previous[cache+256+i]=0;
    sums[i]=v;squares[i]=v*v;
    GroupMemoryBarrierWithGroupSync();
    [unroll] for(uint n=128;n>0;n>>=1){
        if(i<n){sums[i]+=sums[i+n];squares[i]+=squares[i+n];}
        GroupMemoryBarrierWithGroupSync();
    }
    float mean=sums[0]/256,variance=squares[0]-sums[0]*mean;
    samples[i]=v-mean;
    GroupMemoryBarrierWithGroupSync();
    if(profile && i==0) InterlockedAdd(result[variance<16384 ? 149 : 150],1);
    if(variance<16384) return;
    // Each profession retains its best icon for area and point sampling.
    // Ten low bits carry the icon index. Equal scores prefer the first one.
    for(uint icon=i;icon<iconCount;icon+=256){
        // Adjacent lanes read adjacent icons for the same sample. Preserve
        // both the order of the dot product and the icon-index tie-break.
        uint start=baseline ? icon*258 : icon;
        uint offset=start+(baseline ? 2 : iconStride);
        uint stride=baseline ? 1 : iconStride;
        float score=0;
        [loop] for(uint u=0;u<256;u++) score+=samples[u]*asfloat(icons[offset+u*stride]);
        score*=rsqrt(variance);
        if(score>.5){
            uint word=(uint(round(min(1.,score)*4194303))<<10)|(1023-icon);
            InterlockedMax(winners[icons[start]],word);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if(i<8){
        previous[cache+256+i]=winners[i];
        InterlockedMax(result[outputBase+i],winners[i]);
    }
}
[numthreads(256,1,1)]
void skills(uint3 gid:SV_GroupID,uint i:SV_GroupIndex){matchSkills(gid,i,false,false);}
[numthreads(256,1,1)]
void skillProfile(uint3 gid:SV_GroupID,uint i:SV_GroupIndex){matchSkills(gid,i,true,false);}
[numthreads(256,1,1)]
void skillBaseline(uint3 gid:SV_GroupID,uint i:SV_GroupIndex){matchSkills(gid,i,true,true);}

// Test-only second dispatch. Its first dispatch evaluated variant zero for
// every slot and every class. The dispatch boundary, not a group barrier,
// makes those winners visible to all nine independent offset groups.
[numthreads(256,1,1)]
void skillOffsetProfile(uint3 gid:SV_GroupID,uint i:SV_GroupIndex){
    if(i==0){
        uint best=0,other=0;
        [unroll] for(uint hero=0;hero<8;hero++){
            uint score=result[12+gid.x*16+hero]>>10;
            other=max(other,min(best,score));
            best=max(best,score);
        }
        // Preserve Detector::vote's 0.85 and 0.16 tests. Require one extra
        // quantization unit so f32 rounding at either boundary always falls
        // back to the full search. No CPU decision or readback in between.
        const uint unit=4194303u;
        gate=(best*100u>=85u*unit+100u && (best-other)*100u>=16u*unit+100u);
        if(gate!=0 && gid.y==0) InterlockedOr(result[151],1u<<gid.x);
    }
    GroupMemoryBarrierWithGroupSync();
    if(gate==0) matchSkills(gid+uint3(0,1,0),i,true,false);
}
// Evaluate cached coordinates with one group per possible right trim.
// The hint never carries an acceptance or a score across frames.
groupshared int reds[128];
float cachedPatch(uint lane,int index,int2 p){
    uint k=4*index,start=art[k],count=art[k+1];
    if(lane==0){
        gate=0;
        if(all(p>=0)&&all(p+int2(art[k+2],art[k+3])<=size)){
            int delta=0;
            [unroll] for(uint j=0;j<8;j+=2)
                delta+=channel(index,p+unpackXY(art[start+j]))-channel(index,p+unpackXY(art[start+j+1]));
            gate=delta>=6;
        }
    }
    GroupMemoryBarrierWithGroupSync();
    uint accepted=gate;
    GroupMemoryBarrierWithGroupSync();
    if(!accepted) return 0;
    Stats s=(Stats)0;
    int r=0;
    for(uint i=lane;i<count;i+=128){
        uint at=start+8+2*i;
        int2 pos=p+unpackXY(art[at]);
        s.add(channel(index,pos),art[at+1]);
        if(index==2) r+=red(pos);
        if(i<24) {values[i]=float4(s.a,s.b,s.aa,s.bb);dots[i]=float2(s.ab,1);}
    }
    GroupMemoryBarrierWithGroupSync();
    if(lane==0 && count>=24){
        float4 v=0;float ab=0;
        [unroll] for(uint j=0;j<24;j++){v+=values[j];ab+=dots[j].x;}
        if(ncc(24,v.x,v.y,v.z,v.w,ab,150)<.35) gate=0;
    }
    GroupMemoryBarrierWithGroupSync();
    saveStats(lane,s);
    reds[lane]=r;
    [unroll] for(uint n=64;n>0;n>>=1){
        reduceStats(lane,n);
        if(lane<n) reds[lane]+=reds[lane+n];
    }
    GroupMemoryBarrierWithGroupSync();
    float4 v=values[0];
    float score=(gate && (index!=2 || reds[0]>12*int(count))) ?
        ncc(count,v.x,v.y,v.z,v.w,dots[0].x,6.25*count) : 0;
    GroupMemoryBarrierWithGroupSync();
    return score;
}
[numthreads(128,1,1)]
void recheck(uint3 id:SV_GroupID,uint lane:SV_GroupIndex){
    if(lane==0) gate=result[0];
    GroupMemoryBarrierWithGroupSync();
    uint areas=gate;
    GroupMemoryBarrierWithGroupSync();
    if(areas!=3) return;
    // Launch the large selection grid only when both red regions exist.
    if(all(id==0) && lane==0){
        result[112]=(px(500)+17)/16;
        result[113]=(px(560)+9)/8;
        result[114]=4;
    }
    if(!hints[id.z]) return;
    int2 p=unpackXY(hints[id.z]);
    bool ok=false;
    if(id.z<2){
        int index=2*id.z;
        int dx=px(id.z==0?8:6);
        if(id.x>uint(2*dx)) return;
        int2 q=p+int2(px(id.z==0?148:368)+int(id.x)-dx,int(id.y)-1);
        float a=cachedPatch(lane,index,p);
        float b=cachedPatch(lane,index+1,q);
        float mean=id.z==0?.70+.16*(clamp(art[2]/15.,.5,1.)-.5):.82;
        ok=min(a,b)>=(id.z==0?.66:.74) && a+b>=2*mean;
    } else if(id.z==2){
        if(id.x>=2 || id.y!=0) return;
        ok=cachedPatch(lane,4+id.x,p)>=.78;
    } else {
        if(id.x!=0 || id.y!=0 || hints.z) return;
        float a=cachedPatch(lane,6,p);
        float b=cachedPatch(lane,7,p);
        float c=cachedPatch(lane,8,p);
        float full=max(a,b);
        float2 best=0;
        [loop] for(int j=0;j<9;j++){
            int2 pos=p+int2(j%3,j/3)-1;
            Stats s=(Stats)0;
            for(uint i=lane;i<art[37];i+=128){
                uint k=art[36]+4*i;
                int d=rgb(pos+unpackXY(art[k])).r-rgb(pos+unpackXY(art[k+1])).r;
                int2 t=int2(art[k+2],art[k+3]);
                s.a+=d*d;s.b+=t.x*t.x;s.aa+=t.y*t.y;s.bb+=d*t.x;s.ab+=d*t.y;
            }
            saveStats(lane,s);
            [unroll] for(uint n=64;n>0;n>>=1) reduceStats(lane,n);
            GroupMemoryBarrierWithGroupSync();
            float4 sums=values[0];
            best=max(best,float2(sums.w,dots[0].x)*rsqrt(max(1.,sums.x*sums.yz)));
            GroupMemoryBarrierWithGroupSync();
        }
        bool strong=full>=.85 || c>=.84;
        ok=redness(8,p,8)>16 && (strong || (art[26]<165 && full>=.68))
            && best.x>=(strong?.32:.48) && best.x>=best.y+.07;
    }
    if(ok && lane==0){
        InterlockedMax(result[108+id.z],hints[id.z]);
        InterlockedOr(result[1],1u<<id.z);
    }
}
