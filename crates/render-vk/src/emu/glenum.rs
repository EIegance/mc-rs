//! The GL enumerants the emulator reads, as plain `u32`s: the state machine, the pipeline key and the fog maths do not depend on
//! `render-gl`, so they build and test without the `gl-stub` feature. A test with the feature compares every value with the generated
//! bindings.

#![allow(dead_code)]

// capabilities
pub const TEXTURE_2D: u32 = 0x0DE1;
pub const BLEND: u32 = 0x0BE2;
pub const ALPHA_TEST: u32 = 0x0BC0;
pub const DEPTH_TEST: u32 = 0x0B71;
pub const CULL_FACE: u32 = 0x0B44;
pub const LIGHTING: u32 = 0x0B50;
pub const FOG: u32 = 0x0B60;
pub const COLOR_MATERIAL: u32 = 0x0B57;
pub const NORMALIZE: u32 = 0x0BA1;
pub const RESCALE_NORMAL: u32 = 0x803A;
pub const POLYGON_OFFSET_FILL: u32 = 0x8037;
pub const SCISSOR_TEST: u32 = 0x0C11;
pub const STENCIL_TEST: u32 = 0x0B90;
pub const COLOR_LOGIC_OP: u32 = 0x0BF2;
pub const TEXTURE_GEN_S: u32 = 0x0C60;
pub const TEXTURE_GEN_T: u32 = 0x0C61;
pub const TEXTURE_GEN_R: u32 = 0x0C62;
pub const TEXTURE_GEN_Q: u32 = 0x0C63;
pub const LIGHT0: u32 = 0x4000;
pub const LIGHT7: u32 = 0x4007;

// primitives
pub const POINTS: u32 = 0x0000;
pub const LINES: u32 = 0x0001;
pub const LINE_LOOP: u32 = 0x0002;
pub const LINE_STRIP: u32 = 0x0003;
pub const TRIANGLES: u32 = 0x0004;
pub const TRIANGLE_STRIP: u32 = 0x0005;
pub const TRIANGLE_FAN: u32 = 0x0006;
pub const QUADS: u32 = 0x0007;
pub const QUAD_STRIP: u32 = 0x0008;
pub const POLYGON: u32 = 0x0009;

// blend factors
pub const ZERO: u32 = 0;
pub const ONE: u32 = 1;
pub const SRC_COLOR: u32 = 0x0300;
pub const ONE_MINUS_SRC_COLOR: u32 = 0x0301;
pub const SRC_ALPHA: u32 = 0x0302;
pub const ONE_MINUS_SRC_ALPHA: u32 = 0x0303;
pub const DST_ALPHA: u32 = 0x0304;
pub const ONE_MINUS_DST_ALPHA: u32 = 0x0305;
pub const DST_COLOR: u32 = 0x0306;
pub const ONE_MINUS_DST_COLOR: u32 = 0x0307;
pub const SRC_ALPHA_SATURATE: u32 = 0x0308;

// comparison functions
pub const NEVER: u32 = 0x0200;
pub const LESS: u32 = 0x0201;
pub const EQUAL: u32 = 0x0202;
pub const LEQUAL: u32 = 0x0203;
pub const GREATER: u32 = 0x0204;
pub const NOTEQUAL: u32 = 0x0205;
pub const GEQUAL: u32 = 0x0206;
pub const ALWAYS: u32 = 0x0207;

// faces, shading
pub const FRONT: u32 = 0x0404;
pub const BACK: u32 = 0x0405;
pub const FRONT_AND_BACK: u32 = 0x0408;
pub const FLAT: u32 = 0x1D00;
pub const SMOOTH: u32 = 0x1D01;

// matrices
pub const MODELVIEW: u32 = 0x1700;
pub const PROJECTION: u32 = 0x1701;
pub const TEXTURE: u32 = 0x1702;
pub const MATRIX_MODE: u32 = 0x0BA0;
pub const MODELVIEW_MATRIX: u32 = 0x0BA6;
pub const PROJECTION_MATRIX: u32 = 0x0BA7;
pub const TEXTURE_MATRIX: u32 = 0x0BA8;

// textures
pub const TEXTURE0: u32 = 0x84C0;
pub const TEXTURE1: u32 = 0x84C1;
pub const ACTIVE_TEXTURE: u32 = 0x84E0;
pub const CLIENT_ACTIVE_TEXTURE: u32 = 0x84E1;
pub const TEXTURE_BINDING_2D: u32 = 0x8069;
pub const TEXTURE_MAG_FILTER: u32 = 0x2800;
pub const TEXTURE_MIN_FILTER: u32 = 0x2801;
pub const TEXTURE_WRAP_S: u32 = 0x2802;
pub const TEXTURE_WRAP_T: u32 = 0x2803;
pub const NEAREST: u32 = 0x2600;
pub const LINEAR: u32 = 0x2601;
pub const NEAREST_MIPMAP_NEAREST: u32 = 0x2700;
pub const LINEAR_MIPMAP_NEAREST: u32 = 0x2701;
pub const NEAREST_MIPMAP_LINEAR: u32 = 0x2702;
pub const LINEAR_MIPMAP_LINEAR: u32 = 0x2703;
pub const CLAMP: u32 = 0x2900;
pub const REPEAT: u32 = 0x2901;
pub const CLAMP_TO_EDGE: u32 = 0x812F;
pub const CLAMP_TO_BORDER: u32 = 0x812D;
pub const MIRRORED_REPEAT: u32 = 0x8370;
pub const TEXTURE_ENV_MODE: u32 = 0x2200;
pub const MODULATE: u32 = 0x2100;

// pixel formats and types
pub const RED: u32 = 0x1903;
pub const ALPHA: u32 = 0x1906;
pub const RGB: u32 = 0x1907;
pub const RGBA: u32 = 0x1908;
pub const LUMINANCE: u32 = 0x1909;
pub const LUMINANCE_ALPHA: u32 = 0x190A;
pub const BGR: u32 = 0x80E0;
pub const BGRA: u32 = 0x80E1;
pub const BYTE: u32 = 0x1400;
pub const UNSIGNED_BYTE: u32 = 0x1401;
pub const SHORT: u32 = 0x1402;
pub const UNSIGNED_SHORT: u32 = 0x1403;
pub const INT: u32 = 0x1404;
pub const UNSIGNED_INT: u32 = 0x1405;
pub const FLOAT: u32 = 0x1406;
pub const UNSIGNED_INT_8_8_8_8: u32 = 0x8035;
pub const UNSIGNED_INT_8_8_8_8_REV: u32 = 0x8367;
pub const UNPACK_ROW_LENGTH: u32 = 0x0CF2;
pub const UNPACK_SKIP_ROWS: u32 = 0x0CF3;
pub const UNPACK_SKIP_PIXELS: u32 = 0x0CF4;
pub const UNPACK_ALIGNMENT: u32 = 0x0CF5;
pub const PACK_ALIGNMENT: u32 = 0x0D05;

// client arrays
pub const VERTEX_ARRAY: u32 = 0x8074;
pub const NORMAL_ARRAY: u32 = 0x8075;
pub const COLOR_ARRAY: u32 = 0x8076;
pub const TEXTURE_COORD_ARRAY: u32 = 0x8078;

// fog
pub const FOG_MODE: u32 = 0x0B65;
pub const FOG_DENSITY: u32 = 0x0B62;
pub const FOG_START: u32 = 0x0B63;
pub const FOG_END: u32 = 0x0B64;
pub const FOG_COLOR: u32 = 0x0B66;
pub const EXP: u32 = 0x0800;
pub const EXP2: u32 = 0x0801;
/// VK-FOG (not GL): a private `GL_FOG_MODE` value, linear from 0 to `GL_FOG_END` with the amount from the custom curve (`crate::fog_curve`). The client
/// sets it only while this renderer runs.
pub const FOG_CURVE: u32 = crate::fog_curve::MODE_CURVE;
/// `GL_NV_fog_distance`: the mode that measures the fog distance from the eye (`EYE_RADIAL_NV`) instead of along the view axis.
pub const FOG_DISTANCE_MODE_NV: u32 = 0x855A;
pub const EYE_RADIAL_NV: u32 = 0x855B;

// clears, queries
pub const DEPTH_BUFFER_BIT: u32 = 0x0100;
pub const STENCIL_BUFFER_BIT: u32 = 0x0400;
pub const COLOR_BUFFER_BIT: u32 = 0x4000;
pub const VIEWPORT: u32 = 0x0BA2;
pub const DEPTH_RANGE: u32 = 0x0B70;
pub const SCISSOR_BOX: u32 = 0x0C10;
pub const COLOR_CLEAR_VALUE: u32 = 0x0C22;
pub const COLOR_WRITEMASK: u32 = 0x0C23;
pub const DEPTH_WRITEMASK: u32 = 0x0B72;
pub const DEPTH_FUNC: u32 = 0x0B74;
pub const DEPTH_CLEAR_VALUE: u32 = 0x0B73;
pub const CURRENT_COLOR: u32 = 0x0B00;
pub const CURRENT_NORMAL: u32 = 0x0B02;
pub const CURRENT_TEXTURE_COORDS: u32 = 0x0B03;
pub const BLEND_SRC: u32 = 0x0BE1;
pub const BLEND_DST: u32 = 0x0BE0;
pub const CULL_FACE_MODE: u32 = 0x0B45;
pub const ALPHA_TEST_FUNC: u32 = 0x0BC1;
pub const ALPHA_TEST_REF: u32 = 0x0BC2;
pub const COMPILE: u32 = 0x1300;
pub const COMPILE_AND_EXECUTE: u32 = 0x1301;
pub const FRAMEBUFFER_COMPLETE_EXT: u32 = 0x8CD5;
pub const FRAMEBUFFER_EXT: u32 = 0x8D40;
pub const VENDOR: u32 = 0x1F00;
pub const RENDERER: u32 = 0x1F01;
pub const VERSION: u32 = 0x1F02;
pub const EXTENSIONS: u32 = 0x1F03;

// lighting and materials
pub const AMBIENT: u32 = 0x1200;
pub const DIFFUSE: u32 = 0x1201;
pub const SPECULAR: u32 = 0x1202;
pub const POSITION: u32 = 0x1203;
pub const SPOT_DIRECTION: u32 = 0x1204;
pub const SPOT_EXPONENT: u32 = 0x1205;
pub const SPOT_CUTOFF: u32 = 0x1206;
pub const CONSTANT_ATTENUATION: u32 = 0x1207;
pub const LINEAR_ATTENUATION: u32 = 0x1208;
pub const QUADRATIC_ATTENUATION: u32 = 0x1209;
pub const EMISSION: u32 = 0x1600;
pub const SHININESS: u32 = 0x1601;
pub const AMBIENT_AND_DIFFUSE: u32 = 0x1602;
pub const LIGHT_MODEL_LOCAL_VIEWER: u32 = 0x0B51;
pub const LIGHT_MODEL_TWO_SIDE: u32 = 0x0B52;
pub const LIGHT_MODEL_AMBIENT: u32 = 0x0B53;
pub const SHADE_MODEL: u32 = 0x0B54;
pub const COLOR_MATERIAL_FACE: u32 = 0x0B55;
pub const COLOR_MATERIAL_PARAMETER: u32 = 0x0B56;

// texture coordinate generation
pub const S: u32 = 0x2000;
pub const T: u32 = 0x2001;
pub const R: u32 = 0x2002;
pub const Q: u32 = 0x2003;
pub const TEXTURE_GEN_MODE: u32 = 0x2500;
pub const OBJECT_PLANE: u32 = 0x2501;
pub const EYE_PLANE: u32 = 0x2502;
pub const EYE_LINEAR: u32 = 0x2400;
pub const OBJECT_LINEAR: u32 = 0x2401;
pub const SPHERE_MAP: u32 = 0x2402;

// logic ops, polygon offset, lines
pub const LOGIC_OP_MODE: u32 = 0x0BF0;
pub const CLEAR: u32 = 0x1500;
pub const COPY: u32 = 0x1503;
pub const INVERT: u32 = 0x150A;
pub const OR_REVERSE: u32 = 0x150B;
pub const POLYGON_OFFSET_FACTOR: u32 = 0x8038;
pub const POLYGON_OFFSET_UNITS: u32 = 0x2A00;
pub const LINE_WIDTH: u32 = 0x0B21;

// glCallLists element types
pub const TWO_BYTES: u32 = 0x1407;
pub const THREE_BYTES: u32 = 0x1408;
pub const FOUR_BYTES: u32 = 0x1409;

pub const TRUE: u8 = 1;
pub const FALSE: u8 = 0;
