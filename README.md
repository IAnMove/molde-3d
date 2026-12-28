# Molde

**Turn dense 3D models into lighter game assets. Compare the motion before you export.**

Molde is a local mesh optimizer written in Rust for dense, often AI-generated 3D models. Drop in a self-contained GLB, choose a quality preset and play the original and the result side by side. The browser edition runs on your device with WebAssembly. There is no account, upload step or remote inference service.

[Open Molde](https://molde3d.iaen.es/en/) · [Try the animated demo](https://molde3d.iaen.es/editor/?lang=en&example=mimo) · [Download the beta](https://github.com/IAnMove/molde-3d/releases/tag/v0.1.0-beta.5) · [Español](README.es.md)

![Mimo, the included procedural robot, playing the same animation in both panes of the GLB editor](docs/scenes.png)

## Start here

| What you want to do | Open |
| --- | --- |
| Simplify a rigged, animated or static GLB | [GLB editor, offline HTML](https://github.com/IAnMove/molde-3d/releases/download/v0.1.0-beta.5/Molde-Scenes.html) |
| Experiment with static reconstruction, heatmaps and LODs | [Static studio, offline HTML](https://github.com/IAnMove/molde-3d/releases/download/v0.1.0-beta.5/Molde-Studio.html) |
| Use both offline editors, the native GUI and CLI on Windows x64 | [Windows ZIP](https://github.com/IAnMove/molde-3d/releases/download/v0.1.0-beta.5/Molde-Windows-x86_64.zip) |
| Use both offline editors, the native GUI and CLI on Ubuntu x64 | [Ubuntu archive](https://github.com/IAnMove/molde-3d/releases/download/v0.1.0-beta.5/Molde-Ubuntu-x86_64.tar.gz) |

**For animated characters, start with Molde-Scenes.html.** Save it and open it directly in a modern browser with WebGL 2. Try Mimo if you have no GLB handy. The editor follows the browser language on first use and offers an English or Spanish selector. **Download GLB** stays visible above the 3D view on phones, even in expanded mode. The file includes the engine, viewer, font, notices and example generator.

**Recover your last GLB.** The web editor saves one verified output and its measurements in this browser by default. After a reload, use **Last result** on the homepage or in the editor to download it directly, view it in 3D or delete it. The original stays in the live comparison only. Processing another file replaces the saved output on success. You can uncheck **Remember the last optimized GLB in this browser** before processing. In the downloaded HTML, saving is opt-in and depends on browser support for local files. Keep your own downloads, especially in private browsing or on shared devices. Changing site or browser, clearing site data or running low on storage can make a saved copy unavailable.

Unpack a desktop archive before opening it. On Windows, run `Molde.exe` for the static studio or `molde-cli.exe --help` for commands. On Ubuntu, run `./molde gui` or `./molde --help`. The native GUI needs a graphical desktop with OpenGL and imports OBJ, STL, PLY, GLB and glTF. Processing also runs on CPU through the CLI. You can set `MOLDE_LANG=es` or `MOLDE_LANG=en` before launch. The interfaces are bilingual. Some low-level diagnostics, source comments and report fields remain in Spanish.

## A quick test with an AI-generated asset

1. Export an uncompressed binary glTF 2.0 file with embedded images and one internal buffer. Keep your original.
2. Start on **Balanced**. Choose **High detail** for close-ups or **Distant** for background assets.
3. Scrub every clip with the cameras linked. Switch between texture, wireframe and wipe. Check fingers, face, feet, seams and held objects at the intended viewing distance.
4. Open **Stats**. Compare the triangle count and GLB size separately. Download the result as a new GLB and check it in your engine, including blends and attachments.

The target is the fraction of triangles to **keep**. Molde can keep more faces, or preserve the original, if it cannot meet the configured checks. Large assets and long clips can exhaust browser memory. Start with a small file.

### Fewer triangles and smaller textures

- **Auto · Fewer triangles** searches below the usual starting budget under the Balanced limits. Fine features such as glasses or wrinkles may change visibly in a close-up.
- **Auto · 768 px** tightens the sampled rest limit for a 768 px projected diagonal. It also estimates smooth normals for suitable rigid sculptures missing them. Turn smoothing off for hard edges.
- **Mobile · Auto + 1K** uses the wider Auto limits and tries to shrink supported embedded RGB textures. This can change the appearance. Check the texture savings in Stats.

**Prioritize a region.** Choose a GLB, open this option and tap the model. Drag to rotate and pinch or scroll to zoom. Set the radius of the green region. Closing the panel keeps the selection. Choosing another file clears it. Molde gives this region more weight, so other areas may lose detail. With Auto the total triangle count may change. The optional preview needs WebGL 2 and memory to open the original.

On the command line, `--focus 0:0:42:8` selects source mesh 0, primitive 0 and vertex 42 with a radius of 8% of its local diagonal. Indices start at zero. Select one region at a time. Priority fades with distance in the rest pose and applies to all instances of that primitive, including nearby layers. Geometry and animation limits still apply.

Balanced remains the default. Texture resizing is opt-in. The engine can drop unreferenced accessors while repacking a reduced core GLB. This may change accessor indices, so use resolved animation data for comparison. No NVIDIA hardware, CUDA, cloud service or additional download is required for processing.

### What the numbers mean

On Iria, the AI-generated guard in the [interactive comparison](https://molde3d.iaen.es/en/), Balanced reduced **26,893 triangles to 3,296**. The output retained 24 bones and 4 clips. Across 1,237 sampled poses, the maximum measured deviation was 0.6486% of the reference diagonal. The mean silhouette difference at rest was 1.00%. The file shrank from 4,456,208 to 3,595,268 bytes. The demonstration character is not distributed with this project.

You can reproduce the separate **Mimo** example without any external models. The release build produced 11,208 → 3,242 triangles with 4 bones and 2 clips on Balanced. The language smoke test reopens the export with the Khronos glTF Validator. These are individual examples. File size, visual difference, elapsed time and runtime frame rate depend on the input and device.

## What Molde does

- **Animated scenes** use quadric-error edge collapses with checks on geometry, topology, seams, silhouette and motion. The GLB keeps supported scene nodes, skins, animation tracks and materials. Embedded images are preserved unless resizing is enabled. The solver can sample between keyframes and retry with difficult poses. It does not create missing rigs.
- **Static meshes** have a separate experimental reconstruction pipeline. It detects planar regions, fits selected analytic shapes and rebuilds patches with shared boundaries and error-driven refinement. Other methods include projected geodesic cells, voxel and distance-field variants, and QEM baselines. Try a matched triangle count before comparing methods.
- **Validation** includes sampled bidirectional distances, normals, silhouettes and topology. The static studio also offers continuous distance bounds with a work limit. A bound can remain unresolved. Sampling can miss local defects.

![Native studio comparing a synthetic stepped flange at matched triangle counts](docs/studio.png)

### Limits in this beta

Use triangle primitives with uncompressed geometry. The animated browser editor supports up to four joint influences per vertex, with linear or step translation, rotation and scale animation. Animated morph weights, cubic tracks, Draco, compressed mesh buffers and some extensions are unsupported. Unsupported inputs may be rejected. Check UV seams, thin surfaces, shading, deformation and collisions manually. The static studio works on rigid geometry. Use the scene pipeline for skinned files. [Read about the algorithms and evaluation](docs/METHODS.md).

## Command line

These examples use the Ubuntu binary. Substitute `molde-cli.exe` on Windows. Use new output paths.

```sh
./molde scene character.glb reduced.glb --report result.json \
  --ratio 0.045 --error 0.4 --motion-error 0.65 --frames 13 \
  --resolution 448 --uv-seam 2.25 --refine-motion --motion-subdivisions 8 \
  --reproject --rebuild-flat

./molde audit-motion character.glb reduced.glb --report motion.json --subdivisions 8
./molde generate flange flange.glb --density 32
./molde compare flange.glb --methods mold,qem --budget 1200 --matched --out out/flange
```

With a local source build the binaries are in `target/release/`. See [BUILD.md](BUILD.md) for native builds, the browser bundle and offline tests.

## Contributing

Issues with a short reproducible example are welcome. Include the preset, triangle counts, input format, browser or OS, and the first pose or camera angle where the result breaks. Share a generated example if your asset is confidential. Do not publish models you lack the right to redistribute.

## Credits and license

Original concept by **Sol**. Released by **IAnMove** under the [MIT License](LICENSE). Dependencies and fonts retain their respective licenses. See [third-party notices](THIRD_PARTY_NOTICES.txt). Game footage and models shown on the external demo site are outside this source distribution.
