//! A compute meshlet and a vertex shader which pulls its triangle corners.
//! The device buffer contains one fixed-size record per dispatched group.

use super::HostShader;
use super::bitcode::{Attr, Bin, Cast, Term, V, pred};
use super::container::SigElement;
use super::shader::Shader;
use crate::ShaderError;
use crate::native::{HwStage, StageIo};

/// The compute UAV and the raster vertex SRV in the translator's root space.
pub const SLOT_MESH_DATA: u8 = 251;
pub(super) const CULLED: u32 = 1 << 31;
const CLIP_VECTOR_0: u32 = 1 << 22;

pub struct MeshExpansion {
    pub compute: HostShader,
    pub vertex: HostShader,
    pub bytes_per_group: u32,
    pub vertices_per_group: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Packing {
    Original,
    GroupValidation,
    Compact,
}

#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub bytes_per_group: u32,
    pub vertices: u32,
    pub primitives: u32,
    pub clip_columns: u8,
    pub finalize_in_group: bool,
    vertex_stride: u32,
    packing: Packing,
    row_offsets: [u8; 32],
}

impl Layout {
    pub(super) fn new(
        io: &StageIo,
        outputs: &[SigElement],
        prims: &[SigElement],
        packing: Packing,
    ) -> Result<Self, ShaderError> {
        let unsupported = |what| ShaderError::Unsupported { offset: 0, what };
        let StageIo::Ms(mesh) = io else {
            return Err(unsupported("mesh expansion of a non-mesh program"));
        };
        if mesh.topology != 2
            || mesh.lds_bytes != 0
            || !prims.is_empty()
            || !(1..=128).contains(&mesh.threads)
            || !(1..=256).contains(&mesh.max_vertices)
            || !(1..=256).contains(&mesh.max_primitives)
            || outputs
                .iter()
                .any(|e| !matches!(e.kind, 0 | 3 | 6) || e.row.is_none_or(|r| r >= 32)
                    || e.cols == 0 || u16::from(e.col) + u16::from(e.cols) > 4)
            || !outputs
                .iter()
                .any(|e| e.kind == 3 && e.comp == 9 && e.col == 0 && e.cols == 4)
        {
            return Err(unsupported(
                "mesh expansion requires triangle output, a position and no LDS or primitive attributes",
            ));
        }
        // PA_CL_VS_OUT_CNTL: a dense set of enabled clip planes in the
        // first distance vector, with no preceding miscellaneous export.
        // The existing pos1 mapping uses this order. Match the physical
        // mask to the DXIL signature before relying on it.
        let mut clip = outputs.iter().filter(|e| e.kind == 6);
        let clip_columns = match clip.next() {
            None if mesh.clip_cntl == 0 => 0,
            Some(e)
                if e.comp == 9
                    && !e.half
                    && e.index == 0
                    && (1..=4).contains(&e.cols)
                    && clip.next().is_none()
                    && mesh.clip_cntl == (CLIP_VECTOR_0 | ((1u32 << e.cols) - 1)) =>
            {
                e.cols
            }
            _ => {
                return Err(unsupported(
                    "a mesh clip mask outside the first packed distance vector",
                ));
            }
        };
        let rows = outputs.iter().filter_map(|e| e.row).max().unwrap_or(0) + 1;
        let mut row_offsets = [0; 32];
        let payload = if packing == Packing::Compact {
            let mut widths = [0; 32];
            for output in outputs {
                let row = output.row.expect("packed mesh output") as usize;
                widths[row] = widths[row].max(output.col + output.cols);
            }
            let mut components = 0u8;
            for (offset, width) in row_offsets.iter_mut().zip(widths) {
                *offset = components;
                components += width;
            }
            u32::from(components) * 4
        } else {
            rows * 16
        };
        let vertex_stride = (1 + u32::from(clip_columns != 0)) * 4 + payload;
        Ok(Self {
            bytes_per_group: mesh.max_primitives * 4 + mesh.max_vertices * vertex_stride,
            vertices: mesh.max_vertices,
            primitives: mesh.max_primitives,
            clip_columns,
            finalize_in_group: packing == Packing::GroupValidation,
            vertex_stride,
            packing,
            row_offsets,
        })
    }

    pub(super) fn group_base(self, s: &mut Shader, group: V) -> V {
        let stride = s.m.i32(self.bytes_per_group);
        s.m.bin(s.entry, Bin::Mul, group, stride)
    }

    pub(super) fn primitive_at(self, s: &mut Shader, block: usize, base: V, primitive: V) -> V {
        offset(s, block, base, primitive, 4, 0)
    }

    /// The first dword is zero until this invocation exports all of position.
    pub(super) fn vertex_at(self, s: &mut Shader, block: usize, base: V, vertex: V) -> V {
        let stride = if self.packing == Packing::Compact { self.marker_stride() } else { self.vertex_stride };
        offset(
            s,
            block,
            base,
            vertex,
            stride,
            self.primitives * 4,
        )
    }

    pub(super) fn payload_at(self, s: &mut Shader, block: usize, base: V, vertex: V) -> V {
        if self.packing == Packing::Compact {
            let markers = self.marker_stride();
            offset(s, block, base, vertex, self.vertex_stride - markers, self.primitives * 4 + self.vertices * markers)
        } else if self.finalize_in_group {
            // A wave exports the same row for adjacent vertices. Place
            // those 16-byte vectors together instead of striding over a
            // complete vertex for every store. Keep the reservation size
            // unchanged so indirect allocation and draw counts agree.
            offset(s, block, base, vertex, 16, self.primitives * 4)
        } else {
            self.vertex_at(s, block, base, vertex)
        }
    }

    pub(super) fn export_marker_at(self, s: &mut Shader, block: usize, base: V, vertex: V, payload: V) -> V {
        if self.packing == Packing::Compact {
            self.vertex_at(s, block, base, vertex)
        } else {
            payload
        }
    }

    pub(super) fn component(self, e: &SigElement, col: u8) -> u32 {
        let row = e.row.expect("packed mesh output");
        let within = u32::from(e.col + col) * 4;
        if self.packing == Packing::Compact {
            u32::from(self.row_offsets[row as usize]) * 4 + within
        } else if self.finalize_in_group {
            row * 16 * self.vertices + within
        } else {
            self.marker_stride() + row * 16 + within
        }
    }

    fn marker_stride(self) -> u32 {
        (1 + u32::from(self.clip_columns != 0)) * 4
    }

    pub(super) fn clear_vertex(self, s: &mut Shader, block: usize, at: V) {
        let zero = s.m.i32(0);
        if self.clip_columns == 0 {
            write(s, block, at, zero);
        } else {
            write_words(s, block, at, &[zero, zero]);
        }
    }

    fn marker_words(self) -> u32 {
        self.vertices * (1 + u32::from(self.clip_columns != 0))
    }

    pub(super) fn shared_words(self) -> u32 {
        self.marker_words() + self.primitives
    }

    pub(super) fn shared_flag(self, s: &mut Shader, block: usize, vertex: V, clip: bool) -> V {
        shared_word(s, block, vertex, if clip { self.vertices } else { 0 })
    }

    pub(super) fn shared_primitive(self, s: &mut Shader, block: usize, primitive: V) -> V {
        shared_word(s, block, primitive, self.marker_words())
    }
}

fn shared_word(s: &mut Shader, block: usize, index: V, base: u32) -> V {
    let base = s.m.i32(base);
    let index = s.m.bin(block, Bin::Add, index, base);
    let shared = s.lds();
    s.m.element(block, shared, index)
}

fn offset(s: &mut Shader, block: usize, base: V, index: V, stride: u32, tail: u32) -> V {
    let stride = s.m.i32(stride);
    let step = s.m.bin(block, Bin::Mul, index, stride);
    let at = s.m.bin(block, Bin::Add, base, step);
    let tail = s.m.i32(tail);
    s.m.bin(block, Bin::Add, at, tail)
}

pub(super) fn write(s: &mut Shader, block: usize, at: V, value: V) {
    write_words(s, block, at, &[value]);
}

pub(super) fn write_words(s: &mut Shader, block: usize, at: V, values: &[V]) {
    let output = s.root_uav_handle(SLOT_MESH_DATA);
    let undef = s.m.undef(s.t.i32);
    let mut words = [undef; 4];
    words[..values.len()].copy_from_slice(values);
    let (mask, alignment) = (s.m.i8((1 << values.len()) - 1), s.m.i32(4));
    s.op(
        block,
        "rawBufferStore.i32",
        Attr::NoUnwind,
        s.t.void,
        140,
        &[
            output, at, undef, words[0], words[1], words[2], words[3], mask, alignment,
        ],
    );
}

fn load(s: &mut Shader, block: usize, at: V, mask: u8) -> V {
    let input = s.root_srv_handle(SLOT_MESH_DATA);
    let undef = s.m.undef(s.t.i32);
    let (mask, alignment) = (s.m.i8(mask), s.m.i32(4));
    s.op(
        block,
        "rawBufferLoad.f32",
        Attr::ReadOnly,
        s.t.res_ret,
        139,
        &[input, at, undef, mask, alignment],
    )
}

fn word(s: &mut Shader, block: usize, loaded: V, index: u32) -> V {
    let value = s.m.extract(block, loaded, index);
    s.m.cast(block, Cast::Bitcast, value, s.t.i32)
}

fn read(s: &mut Shader, block: usize, at: V) -> V {
    let loaded = load(s, block, at, 1);
    word(s, block, loaded, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::MeshIo;

    #[test]
    fn mesh_expansion_compacts_sparse_output_rows_after_the_marker_plane() {
        let io = StageIo::Ms(MeshIo {
            outputs: Vec::new(), clip_cntl: CLIP_VECTOR_0 | 3, threads: 32, max_vertices: 32,
            max_primitives: 32, topology: 2, lds_bytes: 0,
        });
        let position = SigElement {
            name: "SV_Position".into(), index: 0, kind: 3, comp: 9, interp: 0,
            row: Some(0), col: 0, cols: 4, usage: 15, half: false,
        };
        let generic = SigElement {
            name: "TEXCOORD".into(), kind: 0, row: Some(3), cols: 3, usage: 7, ..position.clone()
        };
        let clip = SigElement {
            name: "SV_ClipDistance".into(), kind: 6, row: Some(6), cols: 2, usage: 3, ..position.clone()
        };
        let outputs = [position, generic, clip];
        let original = Layout::new(&io, &outputs, &[], Packing::Original).unwrap();
        let compact = Layout::new(&io, &outputs, &[], Packing::Compact).unwrap();
        assert_eq!(compact.marker_stride(), 8);
        assert_eq!(outputs.each_ref().map(|output| compact.component(output, 0)), [0, 16, 28]);
        assert_eq!(compact.vertex_stride, 8 + 36);
        assert_eq!(compact.bytes_per_group, 32 * (4 + 8 + 36));
        assert!(compact.bytes_per_group < original.bytes_per_group);
    }
}

/// VertexID selects the corner and InstanceID selects the meshlet. Every
/// corner makes the same validity decision, including the vertex-written
/// masks, so an invalid primitive always has zero area.
pub(super) fn vertex_shader(layout: Layout, outputs: Vec<SigElement>) -> HostShader {
    let mut s = Shader::new(false);
    s.outputs = outputs;
    for (row, (name, kind)) in [("SV_VertexID", 1), ("SV_InstanceID", 2)]
        .into_iter()
        .enumerate()
    {
        s.inputs.push(SigElement {
            name: name.into(),
            index: 0,
            kind,
            comp: 5,
            interp: 0,
            row: Some(row as u32),
            col: 0,
            cols: 1,
            usage: 1,
            half: false,
        });
    }
    let b = s.entry;
    let mut id = |slot| {
        let args = [s.m.i32(slot), s.m.i32(0), s.m.i8(0), s.m.undef(s.t.i32)];
        s.op(b, "loadInput.i32", Attr::ReadNone, s.t.i32, 4, &args)
    };
    let (vertex, group) = (id(0), id(1));
    let base = layout.group_base(&mut s, group);
    let three = s.m.i32(3);
    let primitive = s.m.bin(b, Bin::UDiv, vertex, three);
    let corner = s.m.bin(b, Bin::URem, vertex, three);
    let primitive_at = layout.primitive_at(&mut s, b, base, primitive);
    let packed = read(&mut s, b, primitive_at);
    let zero = s.m.i32(0);
    let one_f = s.m.i32(1f32.to_bits());
    let limit = s.m.i32(layout.vertices);
    let mask = s.m.i32(0x1ff);
    let prim_ok = s.m.cmp(b, pred::SGE, packed, zero);

    let check_corners = s.m.new_block();
    let emit_valid = s.m.new_block();
    let emit_degenerate = s.m.new_block();
    let done = s.m.new_block();
    s.m.terminate(b, Term::CondBr(prim_ok, check_corners, emit_degenerate));

    let at = if layout.finalize_in_group {
        // The producer has validated the whole triangle. Pull only the
        // requested corner, which is within the initialized vertex range.
        let ten = s.m.i32(10);
        let shift = s.m.bin(check_corners, Bin::Mul, corner, ten);
        let shifted = s.m.bin(check_corners, Bin::LShr, packed, shift);
        let index = s.m.bin(check_corners, Bin::And, shifted, mask);
        let at = layout.payload_at(&mut s, check_corners, base, index);
        s.m.terminate(check_corners, Term::Br(emit_valid));
        at
    } else if layout.packing == Packing::Compact {
        // The producer has already rejected out-of-range indices. Check all
        // three markers, since a lane can take a path without a position or
        // clip export, even when another lane emitted this primitive.
        let mut valid = s.m.i32(1);
        for k in 0..3 {
            let shift = s.m.i32(k * 10);
            let shifted = s.m.bin(check_corners, Bin::LShr, packed, shift);
            let index = s.m.bin(check_corners, Bin::And, shifted, mask);
            let address = layout.vertex_at(&mut s, check_corners, base, index);
            let marks = load(&mut s, check_corners, address, if layout.clip_columns == 0 { 1 } else { 3 });
            let position = word(&mut s, check_corners, marks, 0);
            valid = s.m.bin(check_corners, Bin::And, valid, position);
            if layout.clip_columns != 0 {
                let clip = word(&mut s, check_corners, marks, 1);
                valid = s.m.bin(check_corners, Bin::And, valid, clip);
            }
        }
        let valid = s.m.cmp(check_corners, pred::NE, valid, zero);
        let ten = s.m.i32(10);
        let shift = s.m.bin(check_corners, Bin::Mul, corner, ten);
        let shifted = s.m.bin(check_corners, Bin::LShr, packed, shift);
        let index = s.m.bin(check_corners, Bin::And, shifted, mask);
        let at = layout.payload_at(&mut s, check_corners, base, index);
        s.m.terminate(check_corners, Term::CondBr(valid, emit_valid, emit_degenerate));
        at
    } else {
        let mut valid: Option<V> = None;
        let mut at = layout.vertex_at(&mut s, check_corners, base, zero);
        for k in 0..3 {
            let shift = s.m.i32(k * 10);
            let shifted = s.m.bin(check_corners, Bin::LShr, packed, shift);
            let index = s.m.bin(check_corners, Bin::And, shifted, mask);
            let in_bounds = s.m.cmp(check_corners, pred::IULT, index, limit);
            let safe = s.m.select(check_corners, in_bounds, index, zero);
            let address = layout.vertex_at(&mut s, check_corners, base, safe);
            let loaded = load(
                &mut s,
                check_corners,
                address,
                if layout.clip_columns == 0 { 1 } else { 3 },
            );
            let mut written = word(&mut s, check_corners, loaded, 0);
            if layout.clip_columns != 0 {
                let clip_written = word(&mut s, check_corners, loaded, 1);
                written = s.m.bin(check_corners, Bin::And, written, clip_written);
            }
            let written = s.m.cmp(check_corners, pred::NE, written, zero);
            let reachable = s.m.bin(check_corners, Bin::And, in_bounds, written);
            valid = Some(match valid {
                None => reachable,
                Some(prev) => s.m.bin(check_corners, Bin::And, prev, reachable),
            });
            let k = s.m.i32(k);
            let select = s.m.cmp(check_corners, pred::EQ, corner, k);
            at = s.m.select(check_corners, select, address, at);
        }
        s.m.terminate(
            check_corners,
            Term::CondBr(valid.expect("three corners"), emit_valid, emit_degenerate),
        );
        at
    };

    for id in 0..s.outputs.len() {
        let e = &mut s.outputs[id];
        e.usage = (1 << e.cols) - 1;
        let cols = e.cols;
        let float = e.comp == 9;
        let position = e.kind == 3;
        let offset = s.m.i32(layout.component(&s.outputs[id], 0));
        // A signature element's components occupy consecutive dwords.
        let address = s.m.bin(emit_valid, Bin::Add, at, offset);
        let loaded = load(&mut s, emit_valid, address, (1 << cols) - 1);
        for col in 0..cols {
            let val = word(&mut s, emit_valid, loaded, col.into());
            let (name, val) = if float {
                (
                    "storeOutput.f32",
                    s.m.cast(emit_valid, Cast::Bitcast, val, s.t.f32),
                )
            } else {
                ("storeOutput.i32", val)
            };
            let args = [s.m.i32(id as u32), zero, s.m.i8(col), val];
            s.op(emit_valid, name, Attr::NoUnwind, s.t.void, 5, &args);
        }
        // Degenerate path: zero-area triangle with no buffer loads.
        for col in 0..cols {
            let val = if position && col == 3 { one_f } else { zero };
            let (name, val) = if float {
                (
                    "storeOutput.f32",
                    s.m.cast(emit_degenerate, Cast::Bitcast, val, s.t.f32),
                )
            } else {
                ("storeOutput.i32", val)
            };
            let args = [s.m.i32(id as u32), zero, s.m.i8(col), val];
            s.op(emit_degenerate, name, Attr::NoUnwind, s.t.void, 5, &args);
        }
    }
    s.m.terminate(emit_valid, Term::Br(done));
    s.m.terminate(emit_degenerate, Term::Br(done));
    s.m.terminate(done, Term::Ret);
    HostShader {
        stage: HwStage::Vs,
        dxil: s.finish(),
        user_data: Vec::new(),
        samplers: Vec::new(),
        static_samplers: Vec::new(),
        root_cbvs: Vec::new(),
        root_srvs: vec![SLOT_MESH_DATA],
        root_uavs: Vec::new(),
        root_indexed_views: Vec::new(),
    }
}
