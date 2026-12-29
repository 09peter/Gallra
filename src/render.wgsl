// Uniforms, laid out by `Renderer::upload` and `Renderer::render` in render.rs:
//   p[0]  black per 2x2 position (R, G at x odd, G at y odd, B)
//   p[1]  gain per position: wb / (white - black), in monochrome 1 / (white - black)
//   p[2..5] rows of srgb_from_camera, in monochrome the channels' shares, times 2^baseline_ev
//   p[5]  origin (upright coordinates of output pixel 0,0), scale (output px per
//         upright px), orientation (TIFF 1 to 8)
//   p[6]  upright width, height, sensor width, height
//   p[7]  look: x lift (adds x * v * (1 - v)), y share of the S-curve (see `look` in render.rs)
@group(0) @binding(0) var cfa: texture_2d<u32>;
@group(0) @binding(1) var<uniform> p: array<vec4<f32>, 8>;

// Malvar-He-Cutler stencils, 5x5 row-major, centre at index 12. Weights are eighths.
const G_AT_RB: array<f32, 25> = array<f32, 25>(
    0.0, 0.0, -1.0, 0.0, 0.0,
    0.0, 0.0, 2.0, 0.0, 0.0,
    -1.0, 2.0, 4.0, 2.0, -1.0,
    0.0, 0.0, 2.0, 0.0, 0.0,
    0.0, 0.0, -1.0, 0.0, 0.0);
// R at G in an R row, and the same shape for B at G in a B row, transposed. Here: horizontal.
const ROW_G: array<f32, 25> = array<f32, 25>(
    0.0, 0.0, 0.5, 0.0, 0.0,
    0.0, -1.0, 0.0, -1.0, 0.0,
    -1.0, 4.0, 5.0, 4.0, -1.0,
    0.0, -1.0, 0.0, -1.0, 0.0,
    0.0, 0.0, 0.5, 0.0, 0.0);
// The same stencil turned on its side: vertical neighbours.
const COL_G: array<f32, 25> = array<f32, 25>(
    0.0, 0.0, -1.0, 0.0, 0.0,
    0.0, -1.0, 4.0, -1.0, 0.0,
    0.5, 0.0, 5.0, 0.0, 0.5,
    0.0, -1.0, 4.0, -1.0, 0.0,
    0.0, 0.0, -1.0, 0.0, 0.0);
// R at B and B at R.
const DIAG: array<f32, 25> = array<f32, 25>(
    0.0, 0.0, -1.5, 0.0, 0.0,
    0.0, 2.0, 0.0, 2.0, 0.0,
    -1.5, 0.0, 6.0, 0.0, -1.5,
    0.0, 2.0, 0.0, 2.0, 0.0,
    0.0, 0.0, -1.5, 0.0, 0.0);

// Reflects without repeating the edge, so the 2x2 colour pattern keeps its parity.
fn mirror(i: i32, n: i32) -> i32 {
    let period = 2 * (n - 1);
    var j = i % period;
    if j < 0 {
        j += period;
    }
    if j >= n {
        j = period - j;
    }
    return j;
}

// Normalised, white-balanced sample, at most 1. Negative values (sensor noise below black)
// are kept so they average out; the colour is clamped at 0 only after the matrix.
fn norm_at(x: i32, y: i32) -> f32 {
    let pos = u32(x & 1) + 2u * u32(y & 1);
    let v = f32(textureLoad(cfa, vec2<i32>(x, y), 0).r);
    return min((v - p[0][pos]) * p[1][pos], 1.0);
}

// Camera channel of a 2x2 position: 0 R, 1 G, 2 B.
fn channel(pos: u32) -> u32 {
    if pos == 0u {
        return 0u;
    }
    if pos == 3u {
        return 2u;
    }
    return 1u;
}

fn dot25(w: array<f32, 25>, n: array<f32, 25>) -> f32 {
    var s = 0.0;
    for (var k = 0; k < 25; k++) {
        s += w[k] * n[k];
    }
    return s;
}

// Malvar-He-Cutler at one sensor sample. Returns camera RGB.
fn demosaic(sx: i32, sy: i32) -> vec3<f32> {
    let w = i32(p[6].z);
    let h = i32(p[6].w);
    var n: array<f32, 25>;
    for (var k = 0; k < 25; k++) {
        n[k] = norm_at(mirror(sx + k % 5 - 2, w), mirror(sy + k / 5 - 2, h));
    }
    let g_here = n[12];
    let g_est = dot25(G_AT_RB, n) / 8.0;
    let diag_est = dot25(DIAG, n) / 8.0;
    let row_est = dot25(ROW_G, n) / 8.0;
    let col_est = dot25(COL_G, n) / 8.0;
    let odd_x = sx & 1;
    let odd_y = sy & 1;
    if odd_x == 0 && odd_y == 0 {
        return vec3<f32>(n[12], g_est, diag_est);
    }
    if odd_x == 1 && odd_y == 1 {
        return vec3<f32>(diag_est, g_est, n[12]);
    }
    if odd_x == 1 {
        return vec3<f32>(row_est, g_here, col_est);
    }
    return vec3<f32>(col_est, g_here, row_est);
}

// Area average of every sample in the rectangle [lo, hi), per camera channel.
fn box_average(lo: vec2<i32>, hi: vec2<i32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    var count = vec3<f32>(0.0);
    for (var y = lo.y; y < hi.y; y++) {
        for (var x = lo.x; x < hi.x; x++) {
            // A one-hot mask, not a write to a component at a run-time index, which FXC refuses.
            let c = channel(u32(x & 1) + 2u * u32(y & 1));
            let mask = vec3<f32>(f32(c == 0u), f32(c == 1u), f32(c == 2u));
            sum = sum + mask * norm_at(x, y);
            count = count + mask;
        }
    }
    return sum / max(count, vec3<f32>(1.0));
}

// Upright point -> sensor point, for TIFF orientations 1 to 8. Works on pixel edges too.
fn to_sensor(u: vec2<f32>, orientation: u32, s: vec2<f32>) -> vec2<f32> {
    switch orientation {
        case 2u: { return vec2<f32>(s.x - u.x, u.y); }
        case 3u: { return vec2<f32>(s.x - u.x, s.y - u.y); }
        case 4u: { return vec2<f32>(u.x, s.y - u.y); }
        case 5u: { return vec2<f32>(u.y, u.x); }
        case 6u: { return vec2<f32>(u.y, s.y - u.x); }
        case 7u: { return vec2<f32>(s.x - u.y, s.y - u.x); }
        case 8u: { return vec2<f32>(s.x - u.y, u.x); }
        default: { return u; }
    }
}

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let origin = p[5].xy;
    let scale = p[5].z;
    let orientation = u32(p[5].w);
    let upright = p[6].xy;
    let sensor = p[6].zw;
    let pix = floor(frag.xy);
    let u = origin + (pix + 0.5) / scale;
    if u.x < 0.0 || u.y < 0.0 || u.x >= upright.x || u.y >= upright.y {
        return vec4<f32>(0.0);
    }

    var cam: vec3<f32>;
    if scale < 1.0 {
        // Scaled down: average the whole footprint. Two samples minimum per axis keeps all
        // three colours in every footprint.
        let e0 = to_sensor(origin + pix / scale, orientation, sensor);
        let e1 = to_sensor(origin + (pix + 1.0) / scale, orientation, sensor);
        let edge_lo = min(e0, e1);
        let edge_hi = max(e0, e1);
        let max_lo = vec2<i32>(i32(sensor.x) - 2, i32(sensor.y) - 2);
        let lo = clamp(vec2<i32>(floor(edge_lo)), vec2<i32>(0), max_lo);
        let hi = min(max(vec2<i32>(floor(edge_hi)), lo + 2), vec2<i32>(sensor));
        cam = box_average(lo, hi);
    } else {
        // Actual size or enlarged: demosaic the sample under the centre of the pixel.
        let s = to_sensor(u, orientation, sensor);
        let site = clamp(vec2<i32>(floor(s)), vec2<i32>(0), vec2<i32>(sensor) - 1);
        cam = demosaic(site.x, site.y);
    }

    // Clamped at 0 here, after the matrix: the noise below black has averaged out by now.
    let lin = clamp(vec3<f32>(dot(p[2].xyz, cam), dot(p[3].xyz, cam), dot(p[4].xyz, cam)), vec3<f32>(0.0), vec3<f32>(1.0));
    let encoded = select(
        1.055 * pow(lin, vec3<f32>(1.0 / 2.4)) - 0.055,
        12.92 * lin,
        lin <= vec3<f32>(0.0031308));
    // The look: the same lift and S-curve as `look` in render.rs.
    let w = encoded + p[7].x * encoded * (1.0 - encoded);
    let looked = (1.0 - p[7].y) * w + p[7].y * w * w * (3.0 - 2.0 * w);
    return vec4<f32>(looked, 1.0);
}
