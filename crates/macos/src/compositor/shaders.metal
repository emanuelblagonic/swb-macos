// The shaders of the compositor. The structs have the layout that plan.rs
// writes. All positions are in px of the surface that is drawn to; all colors
// are premultiplied sRGB values.

#include <metal_stdlib>
using namespace metal;

// ----- Quads -----

constant uint EXACT = 1;    // The pixels as they are, moved by `offset`.
constant uint NEAREST = 2;  // The nearest pixel, not bilinear.

struct Quad {
    float4 corners[4];  // Clip space, in the order of a triangle strip.
    float2 texels[4];   // The same corners in px of the texture.
    float4 limits;      // Where the texture may be sampled: left, top, right, bottom.
    int2 offset;        // EXACT: px of the surface minus px of the texture.
    float opacity;
    uint flags;
    uint first_box;     // The rounded boxes of the clip.
    uint box_count;
    uint first_step;    // The color steps.
    uint step_count;
};

struct RoundedBox {
    float4 rect;     // Left, top, right, bottom.
    float4 radii_x;  // Top-left, top-right, bottom-right, bottom-left.
    float4 radii_y;
};

struct ColorStep {
    uint kind;  // 0: linear (slope, intercept), 1: matrix, 2: opacity.
    float values[9];
    uint unused[2];
};

struct QuadVertex {
    float4 position [[position]];
    float2 texel;
    uint quad [[flat]];
};

vertex QuadVertex quad_vertex(uint corner [[vertex_id]],
                              uint quad [[instance_id]],
                              constant Quad *quads [[buffer(0)]]) {
    return { quads[quad].corners[corner], quads[quad].texels[corner], quad };
}

// How far a corner with the radius `radius` in the direction of the result
// moves the edge inwards, at the distance `depth` from the end of the edge.
static float inset(float radius, float other_radius, float depth) {
    if (depth >= other_radius) {
        return 0;
    }
    float d = 1 - depth / other_radius;
    return radius * (1 - sqrt(max(0.0, 1 - d * d)));
}

// Where a row (y = t) is inside the box: left and right.
static float2 row_extent(constant RoundedBox &box, float t) {
    float up = t - box.rect.y, down = box.rect.w - t;
    float left = max(inset(box.radii_x[0], box.radii_y[0], up),
                     inset(box.radii_x[3], box.radii_y[3], down));
    float right = max(inset(box.radii_x[1], box.radii_y[1], up),
                      inset(box.radii_x[2], box.radii_y[2], down));
    return float2(box.rect.x + left, box.rect.z - right);
}

// Where a column (x = t) is inside the box: top and bottom.
static float2 column_extent(constant RoundedBox &box, float t) {
    float before = t - box.rect.x, after = box.rect.z - t;
    float top = max(inset(box.radii_y[0], box.radii_x[0], before),
                    inset(box.radii_y[1], box.radii_x[1], after));
    float bottom = max(inset(box.radii_y[3], box.radii_x[3], before),
                       inset(box.radii_y[2], box.radii_x[2], after));
    return float2(box.rect.y + top, box.rect.w - bottom);
}

// How much of the pixel with the top-left corner `pixel` is inside the box.
//
// Beside the corners this is the area of a rectangle. At a corner the pixel is
// cut into strips. A strip's length inside the box is exact; the strips lie
// across the edge, so their length changes slowly from one to the next.
static float coverage(constant RoundedBox &box, float2 pixel) {
    constexpr int STRIPS = 8;
    float2 lo = max(pixel, box.rect.xy), hi = min(pixel + 1, box.rect.zw);
    if (any(hi <= lo)) {
        return 0;
    }
    float2 size = hi - lo, middle = (lo + hi) / 2;
    bool corner = false, rows = false;
    for (int k = 0; k < 4; k++) {
        float2 radii = float2(box.radii_x[k], box.radii_y[k]);
        bool at_right = k == 1 || k == 2, at_bottom = k >= 2;
        float2 center = float2(at_right ? box.rect.z - radii.x : box.rect.x + radii.x,
                               at_bottom ? box.rect.w - radii.y : box.rect.y + radii.y);
        if ((at_right ? hi.x > center.x : lo.x < center.x) &&
            (at_bottom ? hi.y > center.y : lo.y < center.y)) {
            float2 normal = abs(middle - center) / (radii * radii);
            corner = true;
            rows = normal.x >= normal.y;
            break;
        }
    }
    if (!corner) {
        return size.x * size.y;
    }
    float sum = 0;
    for (int i = 0; i < STRIPS; i++) {
        float at = (i + 0.5) / STRIPS;
        float2 inside = rows ? row_extent(box, lo.y + size.y * at)
                             : column_extent(box, lo.x + size.x * at);
        float2 strip = rows ? float2(lo.x, hi.x) : float2(lo.y, hi.y);
        sum += max(0.0, min(strip.y, inside.y) - max(strip.x, inside.x));
    }
    return sum / STRIPS * (rows ? size.y : size.x);
}

// The color steps on a premultiplied color: they work on the color without
// the alpha and clamp after each step.
static float4 apply_steps(float4 color, constant ColorStep *steps, uint count) {
    if (count == 0 || color.a <= 0) {
        return color;
    }
    float3 rgb = color.rgb / color.a;
    float alpha = color.a;
    for (uint i = 0; i < count; i++) {
        constant ColorStep &step = steps[i];
        constant float *m = step.values;
        if (step.kind == 0) {
            rgb = saturate(rgb * m[0] + m[1]);
        } else if (step.kind == 1) {
            rgb = saturate(float3(dot(float3(m[0], m[1], m[2]), rgb),
                                  dot(float3(m[3], m[4], m[5]), rgb),
                                  dot(float3(m[6], m[7], m[8]), rgb)));
        } else {
            alpha = saturate(alpha * m[0]);
        }
    }
    return float4(rgb * alpha, alpha);
}

fragment float4 quad_fragment(QuadVertex in [[stage_in]],
                              constant Quad *quads [[buffer(0)]],
                              constant RoundedBox *boxes [[buffer(1)]],
                              constant ColorStep *steps [[buffer(2)]],
                              texture2d<float> source [[texture(0)]]) {
    constexpr sampler linear(coord::pixel, address::clamp_to_zero, filter::linear);
    constexpr sampler nearest(coord::pixel, address::clamp_to_zero, filter::nearest);
    constant Quad &quad = quads[in.quad];
    float4 color;
    if (quad.flags & EXACT) {
        color = source.read(uint2(int2(in.position.xy) - quad.offset));
    } else {
        float2 at = clamp(in.texel, quad.limits.xy, quad.limits.zw);
        color = (quad.flags & NEAREST) ? source.sample(nearest, at) : source.sample(linear, at);
    }
    color = apply_steps(color, steps + quad.first_step, quad.step_count);
    float visible = quad.opacity;
    for (uint i = 0; i < quad.box_count && visible > 0; i++) {
        visible *= coverage(boxes[quad.first_box + i], floor(in.position.xy));
    }
    return color * visible;
}

// ----- Filters -----

// A pass that draws a box of the source to the top-left corner of the target.
struct Pass {
    float2 origin;  // The box in the source: its top-left px and its size.
    float2 size;
    float2 ratio;   // Px of the source for one px of the target.
    float sigma;    // The standard deviation in px of the source.
    uint vertical;  // The direction of the blur.
    uint first_step;
    uint step_count;
    uint unused[2];
};

struct PassVertex {
    float4 position [[position]];
};

// One triangle that covers the viewport.
vertex PassVertex pass_vertex(uint corner [[vertex_id]]) {
    float2 at = float2(corner == 1 ? 3 : -1, corner == 2 ? 3 : -1);
    return { float4(at, 0, 1) };
}

// Copies the box, scaled to the target, with the color steps.
fragment float4 colors_fragment(PassVertex in [[stage_in]],
                                constant Pass &pass [[buffer(0)]],
                                constant ColorStep *steps [[buffer(2)]],
                                texture2d<float> source [[texture(0)]]) {
    constexpr sampler linear(coord::pixel, address::clamp_to_edge, filter::linear);
    float2 at = clamp(in.position.xy * pass.ratio, 0.5, pass.size - 0.5);
    float4 color = source.sample(linear, pass.origin + at);
    return apply_steps(color, steps + pass.first_step, pass.step_count);
}

// The place of `at` in an image of `size` px that is mirrored at its edges
// (abcd|dcba|abcd). The half px at an edge stays inside: a bilinear sample
// there would read a px beside the box.
static float mirrored(float at, float size) {
    float period = 2 * size;
    at -= period * floor(at / period);
    return clamp(size - abs(size - at), 0.5, size - 0.5);
}

// A Gaussian blur in one direction. With a ratio above 1 the target has fewer
// px than the source; each of them still weighs all px of the source around
// it. Two px of the source take one bilinear sample at the place between them
// that gives both their weights.
fragment float4 blur_fragment(PassVertex in [[stage_in]],
                              constant Pass &pass [[buffer(0)]],
                              texture2d<float> source [[texture(0)]]) {
    constexpr sampler linear(coord::pixel, address::clamp_to_edge, filter::linear);
    float2 center = in.position.xy * pass.ratio;
    float along = pass.vertical ? center.y : center.x;
    float size = pass.vertical ? pass.size.y : pass.size.x;
    float exponent = -0.5 / (pass.sigma * pass.sigma);
    int radius = int(ceil(3 * pass.sigma));
    float first = floor(along) - radius + 0.5;
    float4 sum = 0;
    float total = 0;
    for (int i = 0; i <= radius; i++) {
        float at = first + 2 * i;
        float2 distance = float2(at, at + 1) - along;
        float2 weights = exp(distance * distance * exponent);
        float weight = weights.x + weights.y;
        if (weight < 1e-9) {
            continue;
        }
        float place = mirrored(at + weights.y / weight, size);
        float2 sample = pass.vertical ? float2(center.x, place) : float2(place, center.y);
        sum += weight * source.sample(linear, pass.origin + sample, level(0));
        total += weight;
    }
    return sum / total;
}
