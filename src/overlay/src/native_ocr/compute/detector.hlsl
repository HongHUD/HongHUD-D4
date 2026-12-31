// FP32 polynomial coefficients and evaluation order adapted from MLAS in
// Microsoft ONNX Runtime (erf.cpp, logistic.cpp, gelu.cpp and FMA3 kernels).
// Copyright (c) Microsoft Corporation. MIT license, see NOTICE.md.
// Compile these entries with D3DCOMPILE_IEEE_STRICTNESS. Explicit mad() calls
// represent fused multiply-adds, while separate adds preserve the order of
// the x64 AVX2/FMA3 backend. Numerical parity still requires device testing.
// FP32 text detector for tiny_det.onnx. The original pixel dimensions are
// passed to every layer. Feature planes are [channels / 4, h, w, 4].
StructuredBuffer<float4> coeff : register(t0);
StructuredBuffer<float4> norm : register(t3);
RWStructuredBuffer<float4> feat : register(u0);
cbuffer Params : register(b0) {
    uint W, H, src, dst;
    uint kernel, ci, co, op;
    uint parent, aux, gates, kernel3;
    uint kernel2, reserved, stride, layerIndex;
};

precise float4 accumulate(precise float4 acc, float4 x, uint k) {
    acc = mad(x.x, coeff[k], acc);
    acc = mad(x.y, coeff[k + 1], acc);
    acc = mad(x.z, coeff[k + 2], acc);
    return mad(x.w, coeff[k + 3], acc);
}

[numthreads(16,8,1)]
void detBegin(uint3 id : SV_DispatchThreadID) {
    if (id.x >= W || id.y >= H) return;
    uint chan = id.z;
    uint base = kernel + 4 + chan * 27;
    // The first NCHW kernel accumulates one plane at a time. The three
    // partial sums meet before the bias and ReLU.
    precise float4 blue=0.0, green=0.0, red=0.0;
    [unroll] for(uint j=0; j<3; ++j) {
        [unroll] for(uint i=0; i<3; ++i) {
            uint x=2*id.x+i-1, y=2*id.y+j-1;
            if(x<W*2 && y<H*2) {
                uint pos=y*W*2+x;
                uint k=base+(j*3+i)*3;
                uint pixel = asuint(feat[src + pos / 4])[pos & 3];
                blue=mad(norm[pixel & 255].x,coeff[k],blue);
                green=mad(norm[(pixel >> 8) & 255].y,coeff[k+1],green);
                red=mad(norm[(pixel >> 16) & 255].z,coeff[k+2],red);
            }
        }
    }
    precise float4 sum=((blue+green)+red)+coeff[kernel+chan];
    feat[dst+(chan*H+id.y)*W+id.x]=max(sum,0.0);
}

// An 8x8 output tile requires a 10x10 window. Gather the four scales
// using the original nearest-neighbour rule, apply their channel gains,
// then reuse each kernel vector on two rows separated by four pixels.
groupshared float4 window[16*100];
[numthreads(128,1,1)]
void detHead(uint3 gp : SV_GroupID, uint lane : SV_GroupIndex) {
    [loop] for(uint i=lane;i<1600;i+=128) {
        uint channel=i/100;
        uint xy=i%100;
        uint x=gp.x*8+xy%10-1, y=gp.y*8+xy/10-1;
        uint layer=channel/4, shift=3-layer;
        uint off=layer==0 ? parent : layer==1 ? aux : layer==2 ? gates : src;
        float4 activated=0.0;
        if (x<W && y<H) {
            uint p=off+((channel%4)*(H>>shift)+(y>>shift))*(W>>shift)+(x>>shift);
            float4 v=feat[p];
            precise float4 scaled=v*feat[kernel3+channel];
            activated=v+scaled;
        }
        window[i]=activated;
    }
    GroupMemoryBarrierWithGroupSync();
    uint c=lane/32, u=lane%8, v=(lane/8)%4;
    precise float4 a=0.0,b=0.0;
    uint k=kernel+4+c*9*64;
    // NCHWc spatial kernels form an independent sum of each eight input
    // channels across all kernel positions, then add the block totals.
    [loop] for(uint block=0;block<16;block+=2) {
        precise float4 av=0.0,bv=0.0;
        [unroll] for(uint j=0;j<3;++j) {
            [unroll] for(uint i=0;i<3;++i) {
                uint start=(v+j)*10+u+i;
                [unroll] for(uint f=0;f<2;++f) {
                    uint t=block+f;
                    uint w=k+(j*3+i)*64+t*4;
                    av=accumulate(av,window[start+100*t],w);
                    bv=accumulate(bv,window[start+40+100*t],w);
                }
            }
        }
        a+=av;b+=bv;
    }
    uint pos=dst+(c*H+gp.y*8+v)*W+gp.x*8+u;
    feat[pos]=max(a+coeff[kernel+c],0.0);
    feat[pos+4*W]=max(b+coeff[kernel+c],0.0);
}

// The x86 package evaluates erf on the FP32 argument x / sqrt(2).
// Use the same polynomial split and exponent reduction as MLAS FMA3.
float4 gelu(float4 x) {
    precise float4 z=min(abs(x)*0.7071067811865475,3.925);
    precise float4 z2=z*z;
    precise float4 small=mad(-5.99104969e-4,z2,4.99339588e-3);
    small=mad(small,z2,-2.67667342e-2);
    small=mad(small,z2,1.12818025e-1);
    small=mad(small,z2,-3.76124859e-1);
    small=mad(small,z2,1.28379151e-1);
    small=mad(small,z,z);
    precise float4 big=mad(1.72948930e-5,z,-3.83208680e-4);
    big=mad(big,z,3.88393435e-3);
    big=mad(big,z,-2.42545605e-2);
    big=mad(big,z,1.06777847e-1);
    big=mad(big,z,6.34846687e-1);
    big=mad(big,z,1.28717512e-1);
    big=-mad(big,z,z);
    precise float4 ex=mad(1.4426950408889634,big,12582912.0)-12582912.0;
    precise float4 f=mad(ex,-6.93145752e-1,big);
    f=mad(ex,-1.42860677e-6,f);
    precise float4 q=mad(1.38319808e-3,f,8.37550033e-3);
    q=mad(q,f,4.16689515e-2);
    q=mad(q,f,1.66664466e-1);
    q=mad(q,f,4.99999851e-1);
    q=mad(q,f,1.0);
    q=mad(q,f,1.0);
    precise float4 tail=1.0-q*asfloat(((int4)ex+127)<<23);
    precise float4 e=z<=0.921875 ? small : tail;
    precise float4 y=(x<0.0 ? -e : e)+1.0;
    return (0.5*x)*y;
}

[numthreads(128,1,1)]
void detProject(uint3 id : SV_DispatchThreadID) {
    uint p=id.x, n=W*H, chan=id.y;
    if (p>=n) return;
    uint base = kernel + co + chan * ci * 4;
    precise float4 sum=0.0;
    // The pointwise kernel flushes its accumulator every 128 channels.
    [loop] for(uint start=0;start<ci;start+=32) {
        precise float4 block=0.0;
        [loop] for(uint c=start;c<min(start+32,ci);++c) {
            block=accumulate(block,feat[src+c*n+p],base+4*c);
        }
        sum+=block;
    }
    sum+=coeff[kernel+chan];
    if (op == 1) sum = max(sum,0.0);
    if (op == 2) sum = gelu(sum);
    feat[dst + chan*n + p] = sum;
}

[numthreads(16,8,1)]
void detDepth3(uint3 id : SV_DispatchThreadID) {
    const uint extent=3;
    if (id.x >= W || id.y >= H) return;
    uint w=W*stride, h=H*stride;
    uint base=kernel + co + id.z*extent*extent;
    precise float4 sum=0.0;
    [unroll] for(uint j=0; j<extent; ++j) {
        [unroll] for(uint i=0; i<extent; ++i) {
            uint x = id.x * stride + i - extent/2, y = id.y * stride + j - extent/2;
            if (x<w && y<h) {
                float4 v = feat[src + (id.z*h+y)*w+x];
                sum = mad(v,coeff[base + j*extent + i],sum);
            }
        }
    }
    feat[dst + (id.z*H + id.y)*W + id.x] = sum + coeff[kernel+id.z];
}

// Model ops ReduceMean and GlobalAveragePool follow different CPU layouts.
groupshared float rowPartial[32];
[numthreads(32,1,1)]
void detMean(uint3 group : SV_GroupID, uint lane : SV_GroupIndex) {
    uint n=W*H, start=src+group.x*n;
    // NCHWc GlobalAveragePool visits the full plane in row-major order.
    // Issue independent channel loads in parallel, preserving the exact
    // sequence of FP32 additions within each channel.
    if(op!=0) {
        if(lane<4) {
            precise float sequential=0.0;
            uint j=0;
            [loop] for(;j+192<=n;j+=192) {
                [unroll] for(uint i=0;i<192;++i) sequential+=feat[start+j+i][lane];
            }
            [loop] for(;j<n;++j) sequential+=feat[start+j][lane];
            rowPartial[lane]=sequential;
        }
        GroupMemoryBarrierWithGroupSync();
        if(lane==0) feat[aux+group.x]=float4(rowPartial[0],rowPartial[1],rowPartial[2],rowPartial[3]);
        return;
    }

    // ReduceMean sees contiguous NCHW planes. For each channel use two
    // four-wide accumulators, merge them, add the last complete quartet,
    // reduce high and low halves, then visit the scalar prefix and tail.
    // One float4 group spans four channels, so only component*n affects
    // the starting address modulo four floats, including partial planes.
    uint component=lane/8, v=lane%8;
    uint prefix=min(n, (0-component*n)&3);
    uint end=prefix+((n-prefix)/8)*8;
    precise float collected=0.0;
    uint pos=prefix+v;
    [loop] for(;pos+31*8<end;pos+=32*8) {
        [unroll] for(uint u=0;u<32;++u) collected+=feat[start+pos+u*8][component];
    }
    [loop] for(;pos<end;pos+=8) collected+=feat[start+pos][component];
    rowPartial[lane]=collected;
    GroupMemoryBarrierWithGroupSync();
    if(lane==0) {
        precise float4 outputSum;
        [unroll] for(uint c=0;c<4;++c) {
            uint p=min(n, (0-c*n)&3);
            uint e=p+((n-p)/8)*8;
            uint base=c*8;
            precise float4 subtotal=float4(rowPartial[base],rowPartial[base+1],rowPartial[base+2],rowPartial[base+3]);
            subtotal+=float4(rowPartial[base+4],rowPartial[base+5],rowPartial[base+6],rowPartial[base+7]);
            if(e+4<=n) {
                [unroll] for(uint q=0;q<4;++q) subtotal[q]+=feat[start+e+q][c];
                e+=4;
            }
            precise float2 pair=subtotal.xy+subtotal.zw;
            precise float value=pair.x+pair.y;
            [loop] for(uint q=0;q<p;++q) value+=feat[start+q][c];
            [loop] for(uint q=e;q<n;++q) value+=feat[start+q][c];
            outputSum[c]=value;
        }
        feat[aux+group.x]=outputSum;
    }
}

groupshared float4 means[40];
groupshared float4 hidden[10];
[numthreads(64,1,1)]
void detGate(uint lane : SV_GroupIndex) {
    if (lane<ci) {
        // One residual correction after the reciprocal multiply reduces
        // implementation-dependent division error on the FP32 path.
        float4 sum=feat[aux+lane];
        precise float den=float(W*H);
        precise float inv=1.0/den;
        precise float4 avg=sum*inv;
        precise float4 err=mad(-den,avg,sum);
        means[lane]=mad(err,inv,avg);
    }
    GroupMemoryBarrierWithGroupSync();
    if (lane<co) {
        precise float4 sum=0.0;
        uint base=kernel+co+lane*ci*4;
        [loop] for(uint start=0;start<ci;start+=32) {
            precise float4 block=0.0;
            [loop] for(uint i=start;i<min(start+32,ci);++i) block=accumulate(block,means[i],base+4*i);
            sum+=block;
        }
        hidden[lane]=max(sum+coeff[kernel+lane],0.0);
    }
    GroupMemoryBarrierWithGroupSync();
    if(lane<ci) {
        precise float4 sum=0.0;
        uint base=kernel2+ci+lane*co*4;
        // A four-channel intermediate takes the planar convolution path.
        if (co==1) {
            precise float4 partial=hidden[0].x*coeff[base];
            partial+=hidden[0].y*coeff[base+1];
            partial+=hidden[0].z*coeff[base+2];
            partial+=hidden[0].w*coeff[base+3];
            sum=partial;
        } else {
            [loop] for(uint i=0;i<co;++i) sum=accumulate(sum,hidden[i],base+4*i);
        }
        sum+=coeff[kernel2+lane];
        float alpha=op==0 ? 0.16666670143604279 : 0.2;
        // HardSigmoid runs after convolution with separate MUL and ADD.
        precise float4 product=sum*alpha;
        precise float4 gain=product+0.5;
        feat[gates+lane]=saturate(gain);
    }
}

[numthreads(16,8,1)]
void detScale(uint3 id : SV_DispatchThreadID) {
    if (id.x>=W || id.y>=H) return;
    uint p=src+(id.z*H+id.y)*W+id.x;
    precise float4 a=feat[p], b=a*feat[gates+id.z];
    b+=a;
    if (parent!=0) b+=feat[parent+(id.z*(H/2)+id.y/2)*(W/2)+id.x/2];
    feat[p]=b;
}

// The two final convolutions transpose a non-overlapping 2x2 kernel. One
// lane computes both halves of four adjacent pixels and writes whole float4
// rows. By this point only [128,192) is live, so [0,64) can hold the map.
float4 logitsAt(uint phase,uint p,uint plane) {
    precise float4 logits=0.0;
    [unroll] for(uint c=0;c<4;++c) {
        precise float4 sum=0.0;
        uint k=kernel+4+(phase*4+c)*16;
        [unroll] for(uint i=0;i<4;++i) sum=accumulate(sum,feat[src+i*plane+p],k+4*i);
        logits=accumulate(logits,max(sum+coeff[kernel+c],0.0),kernel2+1+4*c);
    }
    logits+=coeff[kernel2];
    // The CPU Sigmoid is a rational approximation with a clamped domain.
    // Apply the same Horner polynomials and correct the reciprocal product.
    precise float4 z=clamp(logits,-18.0,18.0);
    precise float4 z2=z*z;
    precise float4 p0=mad(4.37031012579801e-11,z2,1.15627324459942e-7);
    p0=mad(p0,z2,6.08574864600143e-5);
    p0=mad(p0,z2,8.51377133304701e-3);
    p0=mad(p0,z2,2.48287947061529e-1);
    p0*=z;
    precise float4 q0=mad(6.10247389755681e-13,z2,5.76102136993427e-9);
    q0=mad(q0,z2,6.29106785017040e-6);
    q0=mad(q0,z2,1.70198817374094e-3);
    q0=mad(q0,z2,1.16817656904453e-1);
    q0=mad(q0,z2,9.93151921023180e-1);
    precise float4 inv=1.0/q0;
    precise float4 v=p0*inv;
    precise float4 err=mad(-q0,v,p0);
    v=mad(err,inv,v);
    return max(v+0.5,0.0);

}
[numthreads(16,8,1)]
void detFinish(uint3 id : SV_DispatchThreadID) {
    if (id.x>=W || id.y>=H) return;
    uint p=(id.y/2)*W+id.x;
    uint phase=(id.y%2)*2;
    uint n=(H/2)*W;
    float4 a=logitsAt(phase,p,n);
    float4 b=logitsAt(phase+1,p,n);
    uint offset=2*id.y*W+id.x;
    feat[offset]=float4(a.xy,b.xy);
    feat[offset+W]=float4(a.zw,b.zw);
}

// Pooling, two 2x2 convolutions, concatenation, and stride-2 convolution.
// Tile-local halos are actual activations only. SAME_UPPER is applied after
// each activation, including the partial tiles at the right and bottom.
groupshared float4 stage[8*17*9];
groupshared float4 first[2*18*10];
[numthreads(192,1,1)]
void detStem(uint3 group : SV_GroupID, uint lane : SV_GroupIndex) {
    // The stride output is 8x4. Its input window is 17x9 and the preceding
    // 2x2 convolution needs 18x10. One thread computes one pixel per pass.
    uint x0=group.x*16-1, y0=group.y*8-1;
    uint w=2*W, h=2*H;
    uint plane=w*h;
    if(lane<180) {
        uint x=x0 + lane%18, y=y0 + lane/18;
        precise float4 a=0.0,b=0.0;
        if(x<w && y<h) {
            [unroll] for(uint block=0;block<4;block+=2) {
                precise float4 av=0.0,bv=0.0;
                [unroll] for(uint j=0;j<2;j++) {
                    [unroll] for(uint i=0;i<2;i++) {
                        if(x+i<w && y+j<h) {
                            uint start=src+(y+j)*w+x+i;
                            uint k=kernel+2+(j*2+i)*16;
                            [unroll] for(uint c=0;c<2;c++) {
                                uint ch=block+c;
                                float4 v=feat[start+ch*plane];
                                av=accumulate(av,v,k+ch*4);
                                bv=accumulate(bv,v,k+ch*4+64);
                            }
                        }
                    }
                }
                a+=av;b+=bv;
            }
            a+=coeff[kernel]; b+=coeff[kernel+1];
        }
        first[lane]=max(a,0.0);
        first[180+lane]=max(b,0.0);
    }
    GroupMemoryBarrierWithGroupSync();
    precise float4 mixed[8];
    [unroll] for(uint z=0;z<8;z++) mixed[z]=0.0;
    if(lane<153) {
        uint u=lane%17,v=lane/17;
        uint x=x0+u, y=y0+v;
        if(x<w && y<h) {
            [unroll] for(uint j=0;j<2;j++) {
                [unroll] for(uint i=0;i<2;i++) {
                    uint start=src+(y+j)*w+x+i;
                    uint k=kernel2+4+(j*2+i)*8;
                    uint p=(v+j)*18+u+i;
                    float4 a=first[p],b=first[180+p];
                    [unroll] for(uint c=0;c<4;c++) {
                        if(x+i<w && y+j<h) mixed[c]=max(mixed[c],feat[start+c*plane]);
                        mixed[4+c]=accumulate(mixed[4+c],a,k+32*c);
                        mixed[4+c]=accumulate(mixed[4+c],b,k+32*c+4);
                    }
                }
            }
            [unroll] for(uint c=0;c<4;c++) mixed[4+c]+=coeff[kernel2+c];
        }
        [unroll] for(uint c=0;c<8;c++) stage[c*153+lane]=max(mixed[c],0.0);
    }
    GroupMemoryBarrierWithGroupSync();
    uint channel=lane/32;
    uint x=lane%8,y=lane/8%4;
    uint ox=group.x*8+x,oy=group.y*4+y;
    if(channel<4 && ox<W && oy<H) {
        precise float4 sum=0.0;
        uint k=kernel3+4+channel*288;
        [loop] for(uint block=0;block<8;block+=2) {
            precise float4 r=0.0;
            [unroll] for(uint j=0;j<3;j++) {
                [unroll] for(uint i=0;i<3;i++) {
                    uint p=(2*y+j)*17+2*x+i;
                    [unroll] for(uint c=0;c<2;c++) {
                        uint q=block+c;
                        r=accumulate(r,stage[p+q*153],k+(j*3+i)*32+4*q);
                    }
                }
            }
            sum+=r;
        }
        feat[dst+(channel*H+oy)*W+ox]=max(sum+coeff[kernel3+channel],0.0);
    }
}

// Materialize the finest FPN projection in-place. Every workgroup owns its
// columns across all channels, so no other group reads any lane it writes.
groupshared float4 tile[8*32];
[numthreads(32,8,1)]
void detInplace(uint3 g : SV_GroupID, uint3 lane : SV_GroupThreadID) {
    uint p=g.x*32+lane.x, n=W*H;
    tile[lane.y*32+lane.x]=p<n ? feat[src+lane.y*n+p] : 0.0;
    AllMemoryBarrierWithGroupSync();
    if(p<n) {
        uint c=lane.y;
        precise float4 a=0.0,b=0.0;
        uint k=kernel+16+c*32;
        [unroll] for(uint i=0;i<8;++i) {
            float4 v=tile[i*32+lane.x];
            a=accumulate(a,v,k+i*4);
            b=accumulate(b,v,k+i*4+256);
        }
        feat[dst+c*n+p]=a;
        feat[dst+(c+8)*n+p]=b;
    }
}

// Compute the 64-channel depthwise features in workgroup space, then
// consume them immediately in the 16-channel projection.
groupshared float4 partial[16*32];
[numthreads(32,16,1)]
void detPyramid(uint3 gp : SV_GroupID, uint3 lane : SV_GroupThreadID) {
    uint x=gp.x*32+lane.x, y=gp.y;
    uint c=lane.y;
    if(x<W) {
        precise float4 sum=0.0;
        uint k=kernel+16+c*25;
        [unroll] for(uint j=0;j<5;++j) {
            uint sy=y+j-2;
            [unroll] for(uint i=0;i<5;++i) {
                uint sx=x+i-2;
                if(sx<W && sy<H) {
                    float4 v=feat[src+(c*H+sy)*W+sx];
                    sum=mad(v,coeff[k+j*5+i],sum);
                }
            }
        }
        partial[c*32+lane.x]=sum+coeff[kernel+c];
    }
    GroupMemoryBarrierWithGroupSync();
    if(x<W && lane.y<4) {
        precise float4 sum=0.0;
        uint k=kernel2+4+lane.y*64;
        [unroll] for(uint i=0;i<16;++i) {
            sum=accumulate(sum,partial[i*32+lane.x],k+i*4);
        }
        feat[dst+(lane.y*H+y)*W+x]=sum;
    }
}

// Each weight vector contributes to four independent positions in a tile.
// Share expanded activations in the tile and keep their horizontal order.
groupshared float4 expanded[2*16*32];
void fold(uint c,uint pixels,uint group,uint lane) {
    uint lanes=pixels/4, channel=lane/lanes, p=group*pixels+lane%lanes;
    uint n=W*H;
    uint tileOffset=channel*pixels+lane%lanes;
    precise float4 a[4],b[4];
    [unroll] for(uint t=0;t<4;++t) { a[t]=0.0; b[t]=0.0; }
    uint k=kernel+2*c+channel*c*4;
    [loop] for(uint i=0;i<c;++i) {
        float4 gain=op==0 ? 1.0 : feat[gates+i];
        [unroll] for(uint t=0;t<4;++t) {
            float4 v=feat[src + i*n + min(p+t*lanes,n-1)]*gain;
            a[t]=accumulate(a[t],v,k+4*i);
            b[t]=accumulate(b[t],v,k+4*i+c*c*4);
        }
    }
    [unroll] for(uint t=0;t<4;++t) {
        expanded[tileOffset+t*lanes]=gelu(a[t]+coeff[kernel+channel]);
        expanded[tileOffset+t*lanes+c*pixels]=gelu(b[t]+coeff[kernel+channel+c]);
    }
    GroupMemoryBarrierWithGroupSync();
    precise float4 sums[4];
    [unroll] for(uint t=0;t<4;++t) sums[t]=0.0;
    uint start=kernel2+c+channel*2*c*4;
    [loop] for(uint i=0;i<2*c;++i) {
        [unroll] for(uint t=0;t<4;++t) {
            sums[t]=accumulate(sums[t],expanded[i*pixels+lane%lanes+t*lanes],start+i*4);
        }
    }
    [unroll] for(uint t=0;t<4;++t) {
        if(p+t*lanes<n) {
            float4 residual=feat[src+channel*n+p+t*lanes];
            if(op!=0) residual*=feat[gates+channel];
            // Only the ungated branch fuses the skip into the convolution
            // and adds the bias after the residual.
            precise float4 value=op!=0 ? (sums[t]+coeff[kernel2+channel])+residual
                                       : (sums[t]+residual)+coeff[kernel2+channel];
            feat[dst+channel*n+p+t*lanes]=value;
        }
    }
}
[numthreads(64,1,1)] void detFold8(uint3 g : SV_GroupID, uint lane : SV_GroupIndex) { fold(8,32,g.x,lane); }
[numthreads(96,1,1)] void detFold12(uint3 g : SV_GroupID, uint lane : SV_GroupIndex) { fold(12,32,g.x,lane); }
[numthreads(128,1,1)] void detFold16(uint3 g : SV_GroupID, uint lane : SV_GroupIndex) { fold(16,32,g.x,lane); }

// This branch has fewer spatial positions and 160 channels. A separate
// lane per position keeps enough groups active without duplicating work.
void foldLarge(uint c, uint pixels, uint group, uint lane) {
    uint pos=lane%pixels, channel=lane/pixels;
    uint p=group*pixels+pos, n=W*H;
    if(p<n) {
        precise float4 a=0.0,b=0.0;
        uint k=kernel+2*c+channel*c*4;
        [loop] for(uint block=0;block<c;block+=32) {
            precise float4 av=0.0,bv=0.0;
            [loop] for(uint i=block;i<min(c,block+32);++i) {
                float4 v=feat[src+i*n+p];
                if(op!=0) v*=feat[gates+i];
                av=accumulate(av,v,k+4*i);
                bv=accumulate(bv,v,k+4*i+c*c*4);
            }
            a+=av;b+=bv;
        }
        expanded[lane]=gelu(a+coeff[kernel+channel]);
        expanded[lane+c*pixels]=gelu(b+coeff[kernel+channel+c]);
    }
    GroupMemoryBarrierWithGroupSync();
    if(p<n) {
        precise float4 original=feat[src+channel*n+p];
        if(op!=0) original*=feat[gates+channel];
        precise float4 sum=op==0 ? original : 0.0;
        uint k=kernel2+c+channel*2*c*4;
        [loop] for(uint block=0;block<2*c;block+=32) {
            precise float4 av=0.0;
            [loop] for(uint i=block;i<min(2*c,block+32);++i) {
                av=accumulate(av,expanded[i*pixels+pos],k+i*4);
            }
            sum+=av;
        }
        sum+=coeff[kernel2+channel];
        feat[dst+channel*n+p]=op!=0 ? sum+original : sum;
    }
}
[numthreads(320,1,1)] void detFold40(uint3 g : SV_GroupID, uint lane : SV_GroupIndex) { foldLarge(40,8,g.x,lane); }
