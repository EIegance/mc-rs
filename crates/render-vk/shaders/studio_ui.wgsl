// The World Studio's egui painter (ST-VK): egui's meshes in gamma space on a UNORM target, premultiplied alpha (the blend is ONE, ONE_MINUS_SRC_ALPHA),
// exactly the maths of egui_glow's shader on a non-sRGB framebuffer. The viewport quads of the 3D views are ordinary meshes whose texture is the view's image.

struct Pc {
    // the screen size in points
    screen: vec2<f32>,
}

var<immediate> pc: Pc;

@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;

struct VIn {
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
}

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
}

@vertex
fn vs_main(v: VIn) -> VOut {
    var o: VOut;
    o.pos = vec4<f32>(2.0 * v.pos.x / pc.screen.x - 1.0, 2.0 * v.pos.y / pc.screen.y - 1.0, 0.0, 1.0);
    o.uv = v.uv;
    o.color = v.color;
    return o;
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
    return in.color * textureSample(tex, samp, in.uv);
}
