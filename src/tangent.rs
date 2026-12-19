//! Las tangentes son atributos por esquina. El horneador y el exportador usan
//! la misma convención MikkTSpace, incluidas las islas UV reflejadas.
use crate::mesh::*;
use bevy_mikktspace::{Geometry, TangentSpace};
use glam::{DVec3, Vec3, Vec4};

struct Adapter<'a> {
    mesh: &'a Mesh,
    faces: Vec<usize>,
    frames: Vec<[Vec4; 3]>,
}

impl Geometry for Adapter<'_> {
    fn num_faces(&self) -> usize {
        self.faces.len()
    }
    fn num_vertices_of_face(&self, _face: usize) -> usize {
        3
    }
    fn position(&self, face: usize, vert: usize) -> [f32; 3] {
        self.mesh.p[self.mesh.f[self.faces[face]][vert] as usize]
            .as_vec3()
            .to_array()
    }
    fn normal(&self, face: usize, vert: usize) -> [f32; 3] {
        let i = self.faces[face];
        self.mesh.surface[i]
            .normals
            .and_then(|ns| ns[vert].try_normalize())
            .unwrap_or_else(|| self.mesh.normal(i).as_vec3())
            .to_array()
    }
    fn tex_coord(&self, face: usize, vert: usize) -> [f32; 2] {
        self.mesh.surface[self.faces[face]].uv.unwrap()[vert].to_array()
    }
    fn set_tangent(&mut self, space: Option<TangentSpace>, face: usize, vert: usize) {
        let n = Vec3::from_array(self.normal(face, vert));
        let axis = space
            .map(|s| Vec3::from_array(s.tangent()))
            .unwrap_or_default();
        let tangent = (axis - n * axis.dot(n))
            .try_normalize()
            .unwrap_or_else(|| n.any_orthonormal_vector());
        let w = if space.is_some_and(|s| !s.is_orientation_preserving()) {
            -1.
        } else {
            1.
        };
        self.frames[self.faces[face]][vert] = tangent.extend(w);
    }
}

pub struct Tangents(Vec<[Vec4; 3]>);
impl Tangents {
    pub fn new(mesh: &Mesh) -> Self {
        if !mesh.materials.iter().any(|m| m.normal.is_some()) {
            return Self(vec![]);
        }
        let faces = mesh
            .surface
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                (s.uv.is_some() && mesh.materials[s.mat as usize].normal.is_some()).then_some(i)
            })
            .collect();
        Self::for_faces(mesh, faces)
    }
    pub fn for_atlas(mesh: &Mesh) -> Self {
        Self::for_faces(mesh, (0..mesh.f.len()).collect())
    }
    fn for_faces(mesh: &Mesh, faces: Vec<usize>) -> Self {
        if faces.is_empty() {
            return Self(vec![]);
        }
        let mut adapter = Adapter {
            mesh,
            faces,
            frames: vec![[Vec4::ZERO; 3]; mesh.f.len()],
        };
        // La interfaz 1.0 solo representa un error vacío.
        bevy_mikktspace::generate_tangents(&mut adapter).expect("MikkTSpace");
        Self(adapter.frames)
    }
    pub fn get(&self, face: usize, k: usize) -> Vec4 {
        self.0[face][k]
    }
    /// Normal para sombreado en el espacio del modelo, sin iluminación ni cámara.
    pub fn shading(&self, mesh: &Mesh, i: usize, w: DVec3) -> DVec3 {
        let surface = mesh.surface[i];
        let material = &mesh.materials[surface.mat as usize];
        let geo = mesh.normal(i);
        let n = surface
            .normals
            .and_then(|[x, y, z]| {
                (x.as_dvec3() * w.x + y.as_dvec3() * w.y + z.as_dvec3() * w.z).try_normalize()
            })
            .unwrap_or(geo);
        if let (Some(map), Some([a, b, c])) = (&material.normal, surface.uv) {
            let uv = a * w.x as f32 + b * w.y as f32 + c * w.z as f32;
            let [x, y, z, _] = map.sample(uv).map(|p| 2. * p as f32 / 255. - 1.);
            let (t, b) = self.basis(i, w, n.as_vec3());
            return ((t * x + b * y) * material.normal_scale + n.as_vec3() * z)
                .as_dvec3()
                .try_normalize()
                .unwrap_or(n);
        }
        n
    }
    pub fn basis(&self, face: usize, bary: DVec3, n: Vec3) -> (Vec3, Vec3) {
        let [a, b, c] = self.0[face];
        let f = a * bary.x as f32 + b * bary.y as f32 + c * bary.z as f32;
        let t = f.truncate();
        let t = (t - n * n.dot(t))
            .try_normalize()
            .unwrap_or_else(|| n.any_orthonormal_vector());
        (t, n.cross(t) * if f.w < 0. { -1. } else { 1. })
    }
}
