// One client-space input. Each entry consumes only earlier dispatches.
// result: red area bits, selection bits, coarse crest, refined crest,
// modal mask, HUD candidate, then six rail flags and six icon winners.
Texture2D<float4> frame : register(t0);
StructuredBuffer<uint> art : register(t1);
StructuredBuffer<uint> icons : register(t2);
RWStructuredBuffer<uint> result : register(u0);
// Each (slot, sampling phase) owns its 256 samples and eight class winners.
RWStructuredBuffer<uint> previous : register(u1);
cbuffer Layout : register(b0) { int2 size; int2 origin; uint iconCount; uint4 hints; };
int px(int x) { return (size.y*x+720)/1440; }
int2 unpackXY(uint xy) { return int2(xy&65535, xy>>16); }
int3 rgb(int2 p) { return int3(round(frame[origin+p].rgb*255)); }
int red(int2 p) { int3 v=rgb(p); return v.r-max(v.g,v.b); }
int mono(int2 p) { int3 v=rgb(p); return (77*v.r+150*v.g+29*v.b+128)>>8; }
float ncc(float n,float a,float b,float aa,float bb,float ab,float minVar) {
    float va=aa-a*a/n, vb=bb-b*b/n;
    return va>=minVar && va>0 && vb>0 ? (ab-a*b/n)*rsqrt(va*vb) : 0;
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
uint header(uint part,uint variant){return 48+5*(8*part+variant);}
int2 basePos(uint k){return int2(art[k+2],art[k+3]);}
struct Stats {
    float n,a,b,aa,bb,ab;
    void add(float x,float t){n++;a+=x;b+=t;aa+=x*x;bb+=t*t;ab+=x*t;}
    float score(){return ncc(n,a,b,aa,bb,ab,0);}
};
float modalScore(uint k,int2 p,uint step) {
    Stats s=(Stats)0;
    uint start=art[k],count=art[k+1];
    [loop] for(uint i=0;i<count;i+=step){
        uint at=start+2*i;
        s.add(mono(p+unpackXY(art[at])),art[at+1]&255);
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
    if(lane==0) gate=modalScore(k,p,max(1u,count/48))>=.40;
    GroupMemoryBarrierWithGroupSync();
    if(!gate) return false;
    Stats s=(Stats)0;
    [loop] for(uint i=lane;i<count;i+=128){
        uint at=start+2*i;
        s.add(mono(p+unpackXY(art[at])),art[at+1]&255);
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
    uint table=art[k]+2*art[k+1], glyph=lane%32;
    if(lane==0) passed=0;
    GroupMemoryBarrierWithGroupSync();
    [unroll] for(int phase=0;phase<3;phase++){
        Stats s=(Stats)0;
        if(glyph<count){
            uint start=art[table+glyph],end=art[table+glyph+1];
            [loop] for(uint a=start+2*(lane/32);a<end;a+=8){
                int2 xy=unpackXY(art[a]);
                int l=mono(p+xy);
                if(phase!=0) {
                    if(phase==1 && xy.x==0) continue;
                    l+=mono(p+xy+int2(phase==1?-1:1,0));
                }
                s.add(l,art[a+1]);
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
    uint part=gid.z/8+1,k=header(part,gid.z%8);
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

// 03.3 Native HUD. The two globe frames and both action bar decorations
// must agree on one layout. Only the skill reader may use a partial bar.
float scale(){return size.y/1152.;}
int nearest(float x){return int(floor(x+.5));}
float centerAt(uint i){return i==0 ? size.x/scale()/2 : 458+2*i;}
int2 signedXY(uint xy){return int2(int(xy<<16)>>16,int(xy)>>16);}
static const uint bottomScores=115, edgeScores=323, confirmedHud=327;

[numthreads(128,1,1)]
void hudBottom(uint3 group:SV_GroupID,uint lane:SV_GroupIndex){
    uint layout=group.z,part=group.y;
    if(size.y<360 || size.x<size.y || (layout!=0 && group.x>=15)) return;
    uint stride=layout==0?5:3;
    int2 shift=int2(group.x%stride,group.x/stride)-int2(stride/2,2);
    int2 base=int2(layout==0?size.x/2:nearest(centerAt(layout)*scale()),size.y)+shift;
    uint k=448+2*part,start=art[k],count=art[k+1];
    if(count<24) return;
    Stats s=(Stats)0;
    for(uint i=lane;i<count;i+=128){
        uint at=start+2*i;
        int2 p=base+signedXY(art[at]);
        if(all(p>=0)&&all(p<size)) s.add(mono(p),art[at+1]);
    }
    saveStats(lane,s);
    [unroll] for(uint n=64;n>0;n>>=1) reduceStats(lane,n);
    GroupMemoryBarrierWithGroupSync();
    if(lane==0 && dots[0].y==count){
        float score=saturate(scoreAt(0));
        InterlockedMax(result[bottomScores+layout*4+part],asuint(score));
    }
}

[numthreads(128,1,1)]
void hudMap(uint3 group:SV_GroupID,uint lane:SV_GroupIndex){
    if(size.y<360 || size.x<size.y) return;
    uint edge=group.z,k=456+edge*2;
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
[numthreads(52,1,1)]
void hud(uint layout:SV_GroupIndex){
    uint start=bottomScores+4*layout;
    float health=asfloat(result[start]),resource=asfloat(result[start+1]);
    float bar=min(asfloat(result[start+2]),asfloat(result[start+3]));
    if(bar<.80) return;
    // A decoration pair can locate the six slots even with an open panel.
    uint priority=52-layout;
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
float slotX(uint slot){
    precise float center=result[5]!=0 ? centerAt(52-(result[5]&255))*size.y/1152. : size.x*.5;
    precise float x=center+(float(slot)-2.5)*67.35*scale();
    return x;
}
int green(int x,int y){return rgb(int2(x,y)).g;}
bool agrees(int c,int y,int z,int threshold){
    int n=0;
    for(int x=c-12;x<=c+12;x+=12) n+=green(x,y)-green(x,z)>=threshold;
    return n>=2;
}
bool sharp(int c){
    int h=size.y;
    int top=0,shadow=0,trough=0,last=0,gap=0;
    if(h==1351){top=1210;shadow=1216;trough=1291;last=1295;gap=1296;}
    else if(h==1440){top=1290;shadow=1295;trough=1377;last=1380;gap=1382;}
    else if(h==1600){top=1434;shadow=1439;trough=1531;last=1534;gap=1535;}
    else {
        int base=h-nearest(120*scale());
        shadow=h-nearest(115*scale());
        for(top=base-1;top<=base+1;top++) if(agrees(c,top,shadow,24)) break;
        if(top>base+1) return false;
        base=h-nearest(50.4*scale());
        for(trough=base-2;trough<=base+2;trough++)
            if(agrees(c,trough-1,trough,18)&&agrees(c,trough+1,trough,18)) break;
        if(trough>base+2) return false;
        for(last=trough+2;last<=trough+4;last++) if(agrees(c,last,last+1,18)) break;
        if(last>trough+4) return false;
        gap=last+1;
    }
    int n=0;
    for(int x=c-12;x<=c+12;x+=12){
        int v=green(x,trough);
        bool meter=h==1440 && green(x,shadow)<=8 && green(x,1297)>=40 &&
                   green(x,1297)<=50 && green(x,1297)-green(x,1303)>=15;
        n+=(meter || green(x,top)-green(x,shadow)>=24) && green(x,trough-1)-v>=18 &&
           green(x,trough+1)-v>=18 && green(x,last)-green(x,gap)>=18;
    }
    return n>=2;
}
int band(int c,int y){
    int v=0;
    [loop] for(int i=-3;i<=3;i++) v+=green(nearest(c+i*5*scale()),y);
    return v;
}
int extreme(int c,int a,int b,int signum){
    int v=-2000;
    [loop] for(int y=a;y<=b;y++) v=max(v,signum*band(c,y));
    return signum*v;
}
bool soft(int c){
    int top=nearest(size.y-120*scale()),base=nearest(size.y-50.4*scale());
    int d=nearest(2.5*scale()),g=max(1,nearest(1.5*scale()));
    if(extreme(c,top-2,top+2,1)-extreme(c,top+g,top+2*d+1,-1)<98) return false;
    [loop] for(int y=base-2;y<=base+2;y++){
        int v=band(c,y),outer=extreme(c,y+1,y+d,1);
        if(extreme(c,y-d-1,y-1,1)-v>=56 && outer-v>=56 &&
           outer-extreme(c,y+d,y+d+g+1,-1)>=56) return true;
    }
    return false;
}
[numthreads(6,1,1)]
void rails(uint i:SV_GroupIndex){
    if(size.y<540 || size.x<size.y) return;
    float x=slotX(i);
    int c=nearest(x),m=max(13,int(ceil(29*scale())));
    if(c<m || c+m>=size.x || x<52*scale() || x+52*scale()>size.x) return;
    result[6+i]=sharp(c)?2:soft(c)?1:0;
}
float gray(int2 p){return dot(rgb(p),float3(.299,.587,.114));}
groupshared uint visible,changed,winners[8];
groupshared float samples[256],squares[256],sums[256];
[numthreads(256,1,1)]
void skills(uint3 gid:SV_GroupID,uint i:SV_GroupIndex){
    uint slot=gid.x,variant=gid.y;
    if(i==0) visible=result[6+slot];
    GroupMemoryBarrierWithGroupSync();
    if(visible==0) return;
    precise float side=52*scale();
    int2 shift=variant==0 ? int2(0,0) : int2((variant-1)%3,(variant-1)/3)-1;
    precise float2 p=float2(slotX(slot),size.y-79.5*scale())+shift*(side/52.)+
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
    if(variance<16384) return;
    // Each profession retains its best icon for area and point sampling.
    // Ten low bits carry the icon index. Equal scores prefer the first one.
    for(uint icon=i;icon<iconCount;icon+=256){
        uint start=icon*258;
        float score=0;
        [loop] for(uint u=0;u<256;u++) score+=samples[u]*asfloat(icons[start+2+u]);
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
