// GPU Compute Section Mesher: expands compact face jobs into 24-byte [u32; 6]
// Arena records directly in VRAM (matching mesher::packed::packed_vertex).

struct FaceJob {
    // word 0: block x (0..3), y (4..7), z (8..11), axis (12..13), side (14), start (15..16), dir (17)
    orient_and_layer: u32, // low 18 bits: orient, high 14 bits: sprite layer (up to 16383)
    tint_and_alpha: u32,   // 0xRRGGBB | (alpha << 24)
    grays: u32,            // 4x u8 grey levels
    // word 3: uv rect (u0: 0..5, u1: 6..11, v0: 12..17, v1: 18..23, select: 24..31)
    uv_rect: u32,
    // word 4: light0 (0..11), light1 (12..23), ao_codes (24..31)
    light_01: u32,
    // word 5: light2 (0..11), light3 (12..23), layer_hi (24..25)
    light_23: u32,
};

struct PackedRecord {
    w0: u32,
    w1: u32,
    w2: u32,
    w3: u32,
    w4: u32,
    w5: u32,
};

struct DispatchParams {
    job_count: u32,
    dst_slot_offset: u32,
    _pad0: u32,
    _pad1: u32,
};

@group(0) @binding(0) var<uniform> params: DispatchParams;
@group(0) @binding(1) var<storage, read> jobs: array<FaceJob>;
@group(0) @binding(2) var<storage, read_write> arena_records: array<PackedRecord>;

@compute @workgroup_size(64, 1, 1)
fn cs_pack_faces(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if idx >= params.job_count {
        return;
    }

    let j = jobs[idx];
    let orient = j.orient_and_layer & 0x3FFFFu;
    let layer_lo = (j.orient_and_layer >> 18u) & 0x3FFFu;
    let layer_hi = (j.light_23 >> 24u) & 0x3u;
    let layer = layer_lo | (layer_hi << 14u);

    let l0 = j.light_01 & 0xFFFu;
    let l1 = (j.light_01 >> 12u) & 0xFFFu;
    let l2 = j.light_23 & 0xFFFu;
    let l3 = (j.light_23 >> 12u) & 0xFFFu;

    let c0 = (j.light_01 >> 24u) & 0x7u;
    let c1 = (j.light_01 >> 27u) & 0x7u;
    let c2 = (j.light_23 >> 26u) & 0x7u;

    var rec: PackedRecord;
    rec.w0 = j.tint_and_alpha;
    rec.w1 = j.grays;
    rec.w2 = j.uv_rect;
    rec.w3 = layer | (l0 << 16u) | (c0 << 28u);
    rec.w4 = l1 | (l2 << 12u) | (c1 << 24u) | (c2 << 27u);
    rec.w5 = l3 | (orient << 12u);

    arena_records[params.dst_slot_offset + idx] = rec;
}