//! Núcleo sin ventana compartido por la aplicación y la CLI.
pub mod analysis;
#[cfg(not(target_arch = "wasm32"))]
mod appearance;
pub mod cli;
#[cfg(feature = "desktop")]
pub mod desktop;
pub mod experiment;
pub mod fit;
pub mod io;
pub mod lod;
pub mod mesh;
pub mod metrics;
pub mod reconstruct;
pub mod render;
pub mod samples;
pub mod scene;
pub mod search;
pub mod spatial;
mod tangent;
