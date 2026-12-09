// Skinning on the GPU: bend a mesh's bind-pose vertices with its joint
// matrices and write the result into the vertex buffer the renderer draws
// (positions and normals; colors and UVs stay as uploaded).

struct SkinParams {
    count: u32,
    joints: u32,
    _pad0: u32,
    _pad1: u32,
};

@group(0) @binding(0) var<uniform> sp: SkinParams;
// Per vertex: bind-pose position and normal (6 floats).
@group(0) @binding(1) var<storage, read> bind_pose: array<f32>;
// Per vertex: 4 joint indices, then 4 weights (as bits).
@group(0) @binding(2) var<storage, read> skin_weights: array<u32>;
// This character's joints (a window into the frame's joint buffer).
@group(1) @binding(0) var<storage, read> joint_mats: array<mat4x4<f32>>;
// The drawn vertices: VertexRaw, 11 floats (pos, normal, color, uv).
@group(0) @binding(4) var<storage, read_write> out_vertices: array<f32>;

const VERTEX_FLOATS: u32 = 11u;

@compute @workgroup_size(64)
fn cs_skin(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= sp.count) {
        return;
    }
    let b = i * 6u;
    let pos = vec4<f32>(bind_pose[b], bind_pose[b + 1u], bind_pose[b + 2u], 1.0);
    let nrm = vec4<f32>(bind_pose[b + 3u], bind_pose[b + 4u], bind_pose[b + 5u], 0.0);
    let w = i * 8u;
    var m = mat4x4<f32>(vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0));
    for (var k = 0u; k < 4u; k = k + 1u) {
        let weight = bitcast<f32>(skin_weights[w + 4u + k]);
        if (weight > 0.0) {
            let j = min(skin_weights[w + k], sp.joints - 1u);
            m = m + joint_mats[j] * weight;
        }
    }
    let p = (m * pos).xyz;
    var n = (m * nrm).xyz;
    let len = length(n);
    n = select(vec3<f32>(0.0, 1.0, 0.0), n / len, len > 1e-12);
    let o = i * VERTEX_FLOATS;
    out_vertices[o] = p.x;
    out_vertices[o + 1u] = p.y;
    out_vertices[o + 2u] = p.z;
    out_vertices[o + 3u] = n.x;
    out_vertices[o + 4u] = n.y;
    out_vertices[o + 5u] = n.z;
}
