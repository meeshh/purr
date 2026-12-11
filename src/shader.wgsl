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
const LOGO: u32 = 5u;
const WORDMARK: u32 = 6u;
// Both are drawn in one box of LOGO_BOX units: the mark in its left 100, the word after it.
const LOGO_BOX: vec2<f32> = vec2<f32>(272.0, 110.0);

fn sd_segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    return length(pa - ba * clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0));
}

fn sd_triangle(p: vec2<f32>, p0: vec2<f32>, p1: vec2<f32>, p2: vec2<f32>) -> f32 {
    let e0 = p1 - p0;
    let e1 = p2 - p1;
    let e2 = p0 - p2;
    let v0 = p - p0;
    let v1 = p - p1;
    let v2 = p - p2;
    let q0 = v0 - e0 * clamp(dot(v0, e0) / dot(e0, e0), 0.0, 1.0);
    let q1 = v1 - e1 * clamp(dot(v1, e1) / dot(e1, e1), 0.0, 1.0);
    let q2 = v2 - e2 * clamp(dot(v2, e2) / dot(e2, e2), 0.0, 1.0);
    let s = sign(e0.x * e2.y - e0.y * e2.x);
    let d = min(min(vec2<f32>(dot(q0, q0), s * (v0.x * e0.y - v0.y * e0.x)),
                    vec2<f32>(dot(q1, q1), s * (v1.x * e1.y - v1.y * e1.x))),
                    vec2<f32>(dot(q2, q2), s * (v2.x * e2.y - v2.y * e2.x)));
    return -sqrt(d.x) * sign(d.y);
}

fn sd_box(p: vec2<f32>, c: vec2<f32>, half: vec2<f32>) -> f32 {
    let d = abs(p - c) - half;
    return length(max(d, vec2<f32>(0.0))) + min(max(d.x, d.y), 0.0);
}

// A geometric monoline r: a stem, and a shoulder arc from 180° to 45° cut square at the end.
fn sd_r(p: vec2<f32>, x: f32) -> f32 {
    let q = p - vec2<f32>(x + 17.0, 67.0);
    let shoulder = max(max(abs(length(q) - 17.0) - 4.0, q.y), 0.7071 * (q.x + q.y));
    return min(sd_box(p, vec2<f32>(x, 77.5), vec2<f32>(4.0, 10.5)), shoulder);
}

// "purr" set in strokes as heavy as the mark's: x-height 46..88, the p's descender to 106.
fn sd_wordmark(p: vec2<f32>) -> f32 {
    let pee = min(sd_box(p, vec2<f32>(96.0, 76.0), vec2<f32>(4.0, 30.0)), abs(length(p - vec2<f32>(113.0, 67.0)) - 17.0) - 4.0);
    let uq = p - vec2<f32>(163.0, 67.0);
    let you = min(max(abs(length(uq) - 17.0) - 4.0, -uq.y), min(
        sd_box(p, vec2<f32>(146.0, 56.5), vec2<f32>(4.0, 10.5)),
        sd_box(p, vec2<f32>(180.0, 67.0), vec2<f32>(4.0, 21.0))));
    return min(min(pee, you), min(sd_r(p, 196.0), sd_r(p, 236.0)));
}

// The purr mark from macos/icon.svg, in the same 100-unit box (y down): a ring that runs out
// into its tail, and a head with ears cut out of the ring by a little negative space.
fn sd_logo(p: vec2<f32>) -> f32 {
    let head = min(length(p - vec2<f32>(64.6, 38.7)) - 10.0, min(
        sd_triangle(p, vec2<f32>(55.94, 33.7), vec2<f32>(57.9, 23.5), vec2<f32>(62.6, 29.3)),
        sd_triangle(p, vec2<f32>(66.6, 29.3), vec2<f32>(71.3, 23.5), vec2<f32>(73.26, 33.7))));
    let c = vec2<f32>(48.0, 60.0);
    let bottom = vec2<f32>(48.0, 88.0);
    let q = p - c;
    // The ring runs anticlockwise from the bottom round to 215°; the lower-left quarter is open.
    let angle = degrees(atan2(-q.y, q.x));
    var ring = abs(length(q) - 28.0);
    if angle > -145.0 && angle < -90.0 {
        ring = min(length(p - vec2<f32>(25.06, 76.06)), length(p - bottom));
    }
    let body = min(ring, sd_segment(p, bottom, vec2<f32>(18.0, 88.0))) - 4.0;
    return min(max(body, 3.5 - head), head);
}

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
    let logo_px = max(fwidth(in.local.y) * LOGO_BOX.y, 1e-5);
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
        case 5u, 6u: {
            let p = in.local * LOGO_BOX;
            var d = sd_logo(p);
            if in.kind == WORDMARK {
                d = sd_wordmark(p);
            }
            let a = clamp(0.5 - d / logo_px, 0.0, 1.0) * in.color.a;
            return vec4<f32>(in.color.rgb * a, a);
        }
        default: {
            return vec4<f32>(in.color.rgb * in.color.a, in.color.a);
        }
    }
}
