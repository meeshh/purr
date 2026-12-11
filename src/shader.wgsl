struct Globals {
    screen: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var atlas: texture_2d<f32>;

struct Instance {
    @location(0) rect: vec4<f32>,
    @location(1) uv: vec4<f32>,
    @location(2) color: vec4<f32>,
    @location(3) kind: u32,
};

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) @interpolate(flat) kind: u32,
    @location(3) local: vec2<f32>,
};

const RECT: u32 = 0u;
const MASK: u32 = 1u;
const COLOR: u32 = 2u;
const TRIANGLE_UPPER_LEFT: u32 = 3u;
const TRIANGLE_LOWER_RIGHT: u32 = 4u;

@vertex
fn vs_main(@builtin(vertex_index) index: u32, inst: Instance) -> VertexOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    let c = corners[index];
    let p = inst.rect.xy + c * inst.rect.zw;
    var out: VertexOut;
    out.position = vec4<f32>(p.x / globals.screen.x * 2.0 - 1.0, 1.0 - p.y / globals.screen.y * 2.0, 0.0, 1.0);
    out.uv = inst.uv.xy + c * inst.uv.zw;
    out.color = inst.color;
    out.kind = inst.kind;
    out.local = c;
    return out;
}

// Every output is premultiplied alpha.
@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    // Derivatives must be taken in uniform control flow, before the switch.
    let diag = 1.0 - (in.local.x + in.local.y);
    let diag_width = max(fwidth(diag), 1e-5);
    switch in.kind {
        case 1u: {
            let a = textureLoad(atlas, vec2<i32>(floor(in.uv)), 0).a * in.color.a;
            return vec4<f32>(in.color.rgb * a, a);
        }
        case 2u: {
            return textureLoad(atlas, vec2<i32>(floor(in.uv)), 0) * in.color.a;
        }
        case 3u, 4u: {
            // Signed distance to the diagonal, antialiased over one pixel.
            var f = diag;
            if in.kind == TRIANGLE_LOWER_RIGHT {
                f = -f;
            }
            let a = clamp(0.5 + f / diag_width, 0.0, 1.0) * in.color.a;
            return vec4<f32>(in.color.rgb * a, a);
        }
        default: {
            return vec4<f32>(in.color.rgb * in.color.a, in.color.a);
        }
    }
}
