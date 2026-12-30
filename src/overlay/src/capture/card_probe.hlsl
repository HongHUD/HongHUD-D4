// Necessary conditions for the global ItemTooltipTemplate search. The CPU
// still owns the banner, power-label, exact crop and all OCR decisions.
Texture2D<float4> frame : register(t0);
cbuffer Layout : register(b0) { uint2 size; uint2 origin; };
RWStructuredBuffer<uint> result : register(u0);
RWStructuredBuffer<uint> scratch : register(u3);
// Probe parameters shared with the scalar detector via b2.
cbuffer CardLayout : register(b2) {
    uint cols, rows, minSpan, maxGap;
    uint minWidth, maxWidth, reserved, header;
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

// Keep exactly the two tests used by rail extraction and darkness scoring.
// A word contains the hit mask in its low half and the dark mask in its
// high half. Only surviving rail pairs need the original gradient magnitudes.
groupshared uint3 rowColors[16][34];
groupshared uint packedRows[16][32];

uint gradient(uint3 left, uint3 right) {
    int3 d = abs(int3(left) - int3(right));
    return max(d.x, max(d.y, d.z));
}

[numthreads(32,16,1)]
void cardSamples(uint3 id:SV_DispatchThreadID, uint3 tid:SV_GroupThreadID) {
    uint x = id.x, y = id.y;
    uint col = tid.x, row = tid.y;
    rowColors[row][col+1] = sampleColor(min(x, cols-1), y);
    if (col == 0) rowColors[row][0] = sampleColor(x > 0 ? x-1 : 0, y);
    if (col == 31) rowColors[row][33] = sampleColor(min(x+1, cols-1), y);
    GroupMemoryBarrierWithGroupSync();
    uint edge = gradient(rowColors[row][col], rowColors[row][col+2]);
    uint hit = edge >= 15 ? 1 : 0;
    uint dark = rowColors[row][col+1].g < 103 ? 65536 : 0;
    packedRows[row][col] = (hit | dark) << row;
    // Padded lanes in the last group also participate in both barriers.
    GroupMemoryBarrierWithGroupSync();
    if (x >= cols || row != 0) return;
    uint packed = 0;
    [unroll] for (uint j = 0; j < 16; j++) packed |= packedRows[j][col];
    scratch[(y/16)*cols+x] = packed;
}

// After the masks, one row holds counts and up to rows/minSpan further
// rows hold [first, end) pairs. Distinct accepted spans cannot overlap.
uint railBase(uint x) { return cols*(rows/16)+x; }
groupshared uint hits32[12][32];

[numthreads(32,12,1)]
void cardRails(uint3 id:SV_DispatchThreadID, uint3 tid:SV_GroupThreadID) {
    uint x = id.x;
    uint word = 0;
    if (x < cols) {
        uint at = (tid.y*2)*cols+x;
        word = (scratch[at] & 65535) | (scratch[at+cols] << 16);
    }
    hits32[tid.y][tid.x] = word;
    GroupMemoryBarrierWithGroupSync();
    if (x >= cols || tid.y != 0) return;
    uint base = railBase(x), n = 0, first = 0, last = 0, hits = 0;
    [loop] for (uint k = 0; k < 12; k++) {
        uint mask = hits32[k][tid.x];
        // A run starts when none of the previous maxGap+1 rows hit.
        // A block's first run may join the preceding block below.
        uint starts = mask & ~((mask<<1) | (mask<<2) | (mask<<3) | (mask<<4));
        [loop] while (starts != 0) {
            starts &= starts-1;
            // Keep hits below the next start, or all remaining hits when
            // the next start is zero (unsigned subtraction wraps).
            uint part = mask & ((starts & (0u-starts))-1u);
            mask ^= part;
            uint y = k*32+firstbitlow(part);
            if (hits > 0 && y > last+maxGap+1) {
                uint span = last+1-first;
                if (span >= minSpan && hits*5 >= span*3)
                    scratch[base+(++n)*cols] = first | ((last+1)<<16);
                hits = 0;
            }
            if (hits == 0) first = y;
            last = k*32+firstbithigh(part);
            hits += countbits(part);
        }
    }
    uint span = last+1-first;
    if (span >= minSpan && hits*5 >= span*3)
        scratch[base+(++n)*cols] = first | ((last+1)<<16);
    scratch[base] = n;
}

// The final pass reads the completed UAV through an SRV. All branches
// enclosing a barrier use only the group ID and these read-only spans.
StructuredBuffer<uint> railInput : register(t3);
groupshared uint partial[32];

uint edgeAt(uint x, uint y) {
    return min(70u, gradient(sampleColor(x-1,y), sampleColor(x+1,y)));
}

[numthreads(32,1,1)]
void cardPairs(uint3 group:SV_GroupID, uint lane:SV_GroupIndex) {
    uint l = group.x+1, r = l+minWidth+group.y;
    if (l == 1 && group.y == 0 && lane == 0) result[header] = 0x43415244;
    if (r >= cols-1 || r > l+maxWidth) return;
    uint x = railBase(l), y = railBase(r);
    uint nl = railInput[x], nr = railInput[y];
    [loop] for (uint i = 1; i <= nl; i++) {
        [loop] for (uint j = 1; j <= nr; j++) {
            uint a = railInput[x+i*cols], b = railInput[y+j*cols];
            uint2 left = uint2(a & 65535, a>>16), right = uint2(b & 65535, b>>16);
            uint top = max(left.x,right.x), bottom = min(left.y,right.y);
            if (bottom < top+140*rows/1152 || any(abs(int2(left)-int2(right)) > 35)) continue;
            uint score = 0;
            [loop] for (uint q = top+lane; q < bottom; q += 32)
                score += min(edgeAt(l,q),edgeAt(r,q));
            // Same sample grid as x = l+6 .. r-6 by 7, y = top .. bottom by 6.
            uint perRow = (r-l-12+6)/7;
            uint total = perRow*((bottom-top+5)/6);
            uint dark = 0;
            [loop] for (uint at = lane; at < total; at += 32) {
                uint q = top+(at/perRow)*6;
                uint px = l+6+(at%perRow)*7;
                dark += (railInput[(q/16)*cols+px] >> ((q&15)+16)) & 1;
            }
            // Both integer sums fit in separate halves: at most 384*70
            // gradient units and 64*19 dark samples. No subgroup assumptions.
            partial[lane] = score | (dark<<16);
            GroupMemoryBarrierWithGroupSync();
            [unroll] for (uint d = 16; d > 0; d /= 2) {
                if (lane < d) partial[lane] += partial[lane+d];
                GroupMemoryBarrierWithGroupSync();
            }
            if (lane == 0 && (partial[0]&65535)*100 >= 2750*(bottom-top)
                && (partial[0]>>16)*10 >= total*7)
                InterlockedOr(result[header+1],1);
            GroupMemoryBarrierWithGroupSync();
        }
    }
}
