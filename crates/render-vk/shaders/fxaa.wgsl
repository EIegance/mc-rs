// FXAA 3.11, the quality algorithm (F2; Timothy Lottes, NVIDIA; not vanilla): a full-screen pass on the world image before the GUI is drawn.
// The luma of a colour is dot(rgb, (0.299, 0.587, 0.114)) of the gamma-space value (the game draws in gamma space, the algorithm expects it);
// the edge test, the sub-pixel blend and the end-of-edge search follow the published source, with its quality preset 29 step table
// (1, 1.5, 2, 2, 2, 2, 4, 8 texels). The three tuning values come in the push constants (defaults: sub-pixel 0.75, edge threshold 0.166,
// edge threshold minimum 0.0833, the shipped "default" values).

struct Pc {
    // 1 / width, 1 / height
    rcp: vec2<f32>,
    subpix: f32,
    edge: f32,
    edge_min: f32,
}

var<immediate> pc: Pc;

@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
}

// One triangle that covers the target. Positions are Vulkan clip space (y down); the scene image has its row 0 at the top like the target.
@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    var o: VsOut;
    o.pos = vec4<f32>(p[i], 0.0, 1.0);
    return o;
}

fn tap(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(scene, samp, uv, 0.0);
}

fn luma_of(c: vec4<f32>) -> f32 {
    return dot(c.rgb, vec3<f32>(0.299, 0.587, 0.114));
}

fn lum(uv: vec2<f32>) -> f32 {
    return luma_of(tap(uv));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    var posM = in.pos.xy * pc.rcp;
    let rcp = pc.rcp;
    let rgbM = tap(posM);
    let lumaM = luma_of(rgbM);
    var lumaS = lum(posM + vec2<f32>(0.0, rcp.y));
    let lumaE = lum(posM + vec2<f32>(rcp.x, 0.0));
    var lumaN = lum(posM + vec2<f32>(0.0, -rcp.y));
    let lumaW = lum(posM + vec2<f32>(-rcp.x, 0.0));

    let maxSM = max(lumaS, lumaM);
    let minSM = min(lumaS, lumaM);
    let maxESM = max(lumaE, maxSM);
    let minESM = min(lumaE, minSM);
    let maxWN = max(lumaN, lumaW);
    let minWN = min(lumaN, lumaW);
    let rangeMax = max(maxWN, maxESM);
    let rangeMin = min(minWN, minESM);
    let rangeMaxScaled = rangeMax * pc.edge;
    let range = rangeMax - rangeMin;
    let rangeMaxClamped = max(pc.edge_min, rangeMaxScaled);
    if range < rangeMaxClamped {
        return rgbM;
    }

    let lumaNW = lum(posM + vec2<f32>(-rcp.x, -rcp.y));
    let lumaSE = lum(posM + vec2<f32>(rcp.x, rcp.y));
    let lumaNE = lum(posM + vec2<f32>(rcp.x, -rcp.y));
    let lumaSW = lum(posM + vec2<f32>(-rcp.x, rcp.y));

    let lumaNS = lumaN + lumaS;
    let lumaWE = lumaW + lumaE;
    let subpixRcpRange = 1.0 / range;
    let subpixNSWE = lumaNS + lumaWE;
    let edgeHorz1 = (-2.0 * lumaM) + lumaNS;
    let edgeVert1 = (-2.0 * lumaM) + lumaWE;

    let lumaNESE = lumaNE + lumaSE;
    let lumaNWNE = lumaNW + lumaNE;
    let edgeHorz2 = (-2.0 * lumaE) + lumaNESE;
    let edgeVert2 = (-2.0 * lumaN) + lumaNWNE;

    let lumaNWSW = lumaNW + lumaSW;
    let lumaSWSE = lumaSW + lumaSE;
    let edgeHorz4 = (abs(edgeHorz1) * 2.0) + abs(edgeHorz2);
    let edgeVert4 = (abs(edgeVert1) * 2.0) + abs(edgeVert2);
    let edgeHorz3 = (-2.0 * lumaW) + lumaNWSW;
    let edgeVert3 = (-2.0 * lumaS) + lumaSWSE;
    let edgeHorz = abs(edgeHorz3) + edgeHorz4;
    let edgeVert = abs(edgeVert3) + edgeVert4;

    let subpixNWSWNESE = lumaNWSW + lumaNESE;
    var lengthSign = rcp.x;
    let horzSpan = edgeHorz >= edgeVert;
    let subpixA = subpixNSWE * 2.0 + subpixNWSWNESE;

    if !horzSpan {
        lumaN = lumaW;
        lumaS = lumaE;
    } else {
        lengthSign = rcp.y;
    }
    let subpixB = (subpixA * (1.0 / 12.0)) - lumaM;

    let gradientN = lumaN - lumaM;
    let gradientS = lumaS - lumaM;
    var lumaNN = lumaN + lumaM;
    let lumaSS = lumaS + lumaM;
    let pairN = abs(gradientN) >= abs(gradientS);
    let gradient = max(abs(gradientN), abs(gradientS));
    if pairN {
        lengthSign = -lengthSign;
    }
    let subpixC = clamp(abs(subpixB) * subpixRcpRange, 0.0, 1.0);

    var posB = posM;
    var offNP = vec2<f32>(0.0, 0.0);
    if horzSpan {
        offNP.x = rcp.x;
        posB.y = posB.y + lengthSign * 0.5;
    } else {
        offNP.y = rcp.y;
        posB.x = posB.x + lengthSign * 0.5;
    }

    // the search steps, in texels along the edge (preset 29)
    var steps = array<f32, 8>(1.0, 1.5, 2.0, 2.0, 2.0, 2.0, 4.0, 8.0);
    var posN = posB - offNP * steps[0];
    var posP = posB + offNP * steps[0];
    let subpixD = ((-2.0) * subpixC) + 3.0;
    var lumaEndN = lum(posN);
    let subpixE = subpixC * subpixC;
    var lumaEndP = lum(posP);

    if !pairN {
        lumaNN = lumaSS;
    }
    let gradientScaled = gradient * (1.0 / 4.0);
    let lumaMM = lumaM - lumaNN * 0.5;
    let subpixF = subpixD * subpixE;
    let lumaMLTZero = lumaMM < 0.0;

    lumaEndN = lumaEndN - lumaNN * 0.5;
    lumaEndP = lumaEndP - lumaNN * 0.5;
    var doneN = abs(lumaEndN) >= gradientScaled;
    var doneP = abs(lumaEndP) >= gradientScaled;
    for (var i = 1u; i < 8u; i = i + 1u) {
        if doneN && doneP {
            break;
        }
        if !doneN {
            posN = posN - offNP * steps[i];
            lumaEndN = lum(posN) - lumaNN * 0.5;
            doneN = abs(lumaEndN) >= gradientScaled;
        }
        if !doneP {
            posP = posP + offNP * steps[i];
            lumaEndP = lum(posP) - lumaNN * 0.5;
            doneP = abs(lumaEndP) >= gradientScaled;
        }
    }

    var dstN = posM.x - posN.x;
    var dstP = posP.x - posM.x;
    if !horzSpan {
        dstN = posM.y - posN.y;
        dstP = posP.y - posM.y;
    }

    let goodSpanN = (lumaEndN < 0.0) != lumaMLTZero;
    let spanLength = dstP + dstN;
    let goodSpanP = (lumaEndP < 0.0) != lumaMLTZero;
    let spanLengthRcp = 1.0 / spanLength;

    let directionN = dstN < dstP;
    let dst = min(dstN, dstP);
    let goodSpan = select(goodSpanP, goodSpanN, directionN);
    let subpixG = subpixF * subpixF;
    let pixelOffset = (dst * (-spanLengthRcp)) + 0.5;
    let subpixH = subpixG * pc.subpix;

    let pixelOffsetGood = select(0.0, pixelOffset, goodSpan);
    let pixelOffsetSubpix = max(pixelOffsetGood, subpixH);
    if !horzSpan {
        posM.x = posM.x + pixelOffsetSubpix * lengthSign;
    } else {
        posM.y = posM.y + pixelOffsetSubpix * lengthSign;
    }
    return vec4<f32>(tap(posM).rgb, rgbM.a);
}
