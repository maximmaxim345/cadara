// A broad window above the model, a cool strip light and two dark flags. All are
// at infinity so changing the scale of a part never changes its lighting.
const PI = 3.14159265;
const KEY = vec3f(-0.58920853, -0.36825533, 0.71918100);
const KEY_COS = 0.948;

// The light arriving from `w`, in the studio's directions.
fn studio(w: vec3f) -> vec3f {
    let floor = vec3f(0.22, 0.24, 0.27);
    let sky = vec3f(0.55, 0.60, 0.71);
    var radiance = mix(floor, sky, smoothstep(-0.15, 0.5, w.z));
    radiance *= 1.0 - 0.75 * exp(-32.0 * (w.z + 0.12) * (w.z + 0.12));
    let flag = smoothstep(0.62, 0.82, dot(w, vec3f(0.72, 0.68, 0.14)));
    radiance *= 1.0 - 0.85 * flag;
    let panel = smoothstep(KEY_COS, 0.98, dot(w, KEY));
    let strip = smoothstep(0.96, 0.985, dot(w.xy, vec2f(0.398, -0.918)));
    let rim = smoothstep(0.83, 0.87, dot(w, vec3f(-0.34, 0.86, 0.38)));
    let softbox = rim * (1.0 - smoothstep(0.11, 0.16, abs(w.z - 0.37)));
    return radiance + panel * vec3f(7.7, 7.1, 6.3) +
        (strip * 2.2 + softbox * 2.9) * vec3f(0.87, 0.93, 1.0);
}

// A right handed local frame with Z along n (Duff et al., 2017).
fn basis(n: vec3f) -> mat3x3f {
    let s = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (s + n.z);
    let b = n.x * n.y * a;
    return mat3x3f(vec3f(1.0 + s * n.x * n.x * a, s * b, -s * n.x),
                   vec3f(b, s + n.y * n.y * a, -n.y), n);
}

fn azimuth(z: f32, phi: f32) -> vec3f {
    let r = sqrt(max(0.0, 1.0 - z * z));
    return vec3f(r * cos(phi), r * sin(phi), z);
}

// Sample the GGX visible normal by projecting a uniform spherical cap in
// stretched space (Dupuy and Benyoub, 2023).
fn sample_ggx(v: vec3f, alpha: f32, u: f32, phi: f32) -> vec3f {
    let stretched = normalize(vec3f(v.xy * alpha, v.z));
    let h = stretched + azimuth(1.0 - u * (1.0 + stretched.z), phi);
    return normalize(vec3f(alpha * h.xy, max(0.0, h.z)));
}

fn smith(cosine: f32, a2: f32) -> f32 {
    return 2.0 * cosine / (cosine + sqrt(a2 + (1.0 - a2) * cosine * cosine));
}

struct Bounce { direction: vec3f, weight: vec3f }

fn scatter(n: vec3f, wo: vec3f, material: Material, u: vec3f) -> Bounce {
    let albedo = material.base.xyz;
    let metal = material.base.w;
    let alpha = max(0.002, material.finish.x * material.finish.x);
    let a2 = alpha * alpha;
    let tangent = basis(n);
    let v = transpose(tangent) * wo;
    let nv = max(v.z, 1e-5);
    let f0 = mix(vec3f(0.04), albedo, metal);
    let diffuse = albedo * (1.0 - metal) * 0.96;
    let specular = clamp(luminance(f0) / max(0.001, luminance(f0 + diffuse)), 0.12, 1.0);
    let key = from_studio(KEY);
    let key_chance = 0.27 * clamp(1.5 * (dot(key, n) + 0.1), 0.0, 1.0) * (1.0 - specular);
    let glossy_chance = (1.0 - key_chance) * specular;
    let phi = 2.0 * PI * u.y;
    var wi: vec3f;
    if u.z < glossy_chance {
        wi = tangent * reflect(-v, sample_ggx(v, alpha, u.x, phi));
    } else if u.z < glossy_chance + key_chance {
        wi = basis(key) * azimuth(1.0 - u.x * (1.0 - KEY_COS), phi);
    } else {
        wi = tangent * azimuth(sqrt(u.x), phi);
    }
    let nl = dot(n, wi);
    if nl <= 0.0 { return Bounce(wi, vec3f(0.0)); }
    let h = normalize(wo + wi);
    let nh = clamp(dot(n, h), 0.0, 1.0);
    let f = f0 + (1.0 - f0) * pow(clamp(1.0 - dot(wo, h), 0.0, 1.0), 5.0);
    let d = 1.0 - nh * nh + nh * nh * a2;
    let distribution = a2 / (PI * d * d);
    let glossy_pdf = distribution * smith(nv, a2) / (4.0 * nv);
    let light_pdf = select(0.0, 1.0 / (2.0 * PI * (1.0 - KEY_COS)), dot(wi, key) >= KEY_COS);
    let pdf = glossy_chance * glossy_pdf + key_chance * light_pdf +
        (1.0 - glossy_chance - key_chance) * nl / PI;
    let response = f * (glossy_pdf * smith(nl, a2)) + diffuse * (nl / PI);
    return Bounce(wi, response / max(pdf, 1e-8));
}
