// Shared noise for the globe shaders: hashed value noise, quintic.

fn pcg3(v_in: vec3<u32>) -> vec3<u32> {
    var v = v_in * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v = v ^ (v >> vec3<u32>(16u));
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return v;
}

fn hash(c: vec3<i32>) -> f32 {
    let h = pcg3(bitcast<vec3<u32>>(c));
    return f32(h.x & 0xffffffu) / 16777215.0;
}

// Value noise in [0, 1] with quintic smoothing.
fn vnoise(p: vec3<f32>) -> f32 {
    let i = vec3<i32>(floor(p));
    let f = fract(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let a = mix(mix(hash(i), hash(i + vec3<i32>(1, 0, 0)), u.x),
                mix(hash(i + vec3<i32>(0, 1, 0)), hash(i + vec3<i32>(1, 1, 0)), u.x), u.y);
    let b = mix(mix(hash(i + vec3<i32>(0, 0, 1)), hash(i + vec3<i32>(1, 0, 1)), u.x),
                mix(hash(i + vec3<i32>(0, 1, 1)), hash(i + vec3<i32>(1, 1, 1)), u.x), u.y);
    return mix(a, b, u.z);
}

