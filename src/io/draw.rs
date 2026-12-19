//! Preparación de primitivas opacas para dibujo. La métrica es un modelo FIFO
//! de 16 entradas de meshoptimizer, no una medición de tiempo de GPU.
use serde::Serialize;

#[derive(Default, Debug, Clone, Copy, Serialize)]
pub struct DrawStats {
    pub primitives: usize,
    pub vertex_bytes: usize,
    pub index_bytes: usize,
    pub rgba8_bytes: u64,
    pub textures: usize,
    pub render_vertices: usize,
    pub fifo16_before: usize,
    pub fifo16_after: usize,
}

fn transform_count(ids: &[u32], vertices: usize) -> usize {
    meshopt::analyze_vertex_cache(ids, vertices, 16, 0, 0).vertices_transformed as usize
}

/// Para cada nuevo índice se conserva el índice que tenía en los buffers de
/// atributos. El orden de las tres esquinas de cada cara permanece intacto.
fn first_use(indices: &mut [u32], n: usize) -> Vec<usize> {
    let mut previous = Vec::with_capacity(n);
    let mut map = vec![u32::MAX; n];
    for index in indices {
        let id = *index as usize;
        if map[id] == u32::MAX {
            map[id] = previous.len() as u32;
            previous.push(id);
        }
        *index = map[id];
    }
    debug_assert_eq!(previous.len(), n);
    previous
}
pub(super) fn reorder<T: Copy>(values: &mut [T], previous: &[usize]) {
    if values.is_empty() {
        return;
    }
    let copy = values.to_vec();
    for (v, &id) in values.iter_mut().zip(previous) {
        *v = copy[id];
    }
}
impl DrawStats {
    pub(super) fn primitive(
        &mut self,
        ids: &mut Vec<u32>,
        n: usize,
        stride: usize,
        enabled: bool,
    ) -> Option<Vec<usize>> {
        let before = transform_count(ids, n);
        self.primitives += 1;
        self.render_vertices += n;
        self.vertex_bytes += stride * n;
        self.index_bytes += ids.len() * if n < 65536 { 2 } else { 4 };
        self.fifo16_before += before;
        let mut after = before;
        // Todos los vértices se usan. Si cada uno se transforma una sola vez
        // ya se ha alcanzado el mínimo en este modelo.
        let mut permutation = None;
        if enabled && before > n {
            let proposed = meshopt::optimize_vertex_cache(ids, n);
            let count = transform_count(&proposed, n);
            if count < before {
                after = count;
                *ids = proposed;
                permutation = Some(first_use(ids, n));
            }
        }
        self.fifo16_after += after;
        permutation
    }
}
