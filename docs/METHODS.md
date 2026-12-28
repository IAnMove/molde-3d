# How to compare the results

Molde has two paths. Choose the one that matches the data you need to keep.

## Animated scenes

`scene` reads a self-contained glTF 2.0 binary, processes compatible triangle primitives and writes a new GLB. The adaptive strategy ranks edge collapses with quadric error and tests candidate changes against local topology, seams and silhouette. The retained vertices carry source attributes, including their bone influences. The implementation can reproject positions, reconstruct suitable flat regions and retry from the original after finding a difficult pose.

Skinning and animation are read from the source. No rig is inferred. A clip can survive intact while an elbow deforms poorly, so structural checks and visual checks answer different questions. Separate validation deforms source and result at sampled clip times and measures surface error relative to the diagonal in each pose. It can miss changes between sample times, blends, runtime IK, attachments and physics.

### Browser presets

The defaults live in [web/gallery/local.js](../web/gallery/local.js). The solver tries to **keep** the requested share. Constraints or protected parts can leave many more triangles.

| Preset | Target kept | Rest limit | Motion limit | Mean silhouette limit | Mean normal limit |
| --- | ---: | ---: | ---: | ---: | ---: |
| High detail | 9% | 0.23% | 0.48% | 0.45% | 11° |
| Balanced | 4.5% | 0.40% | 0.65% | 1.00% | 15° |
| Distant | 2.5% | 0.60% | 0.90% | 1.50% | 17° |

Rest and motion limits use a reference bounding-box diagonal. The silhouette comparison is a projected mask test. Distinct limits apply to these quantities. Reducing the motion checks can shorten processing but reduces coverage. Use the same input and pose times to compare presets.

**Repeatable check.** Open the GLB editor, choose Balanced and try Mimo. This procedural robot starts at 11,208 triangles with 4 bones and 2 clips. The release produced 3,242 triangles. Play both clips, scrub manually, compare wireframes and export the result. The generator is [example.js](../web/gallery/example.js). No game model or external asset is needed.

**Video case.** The guard is a separate, AI-generated game character. In the browser she went from 26,893 to 3,296 triangles, retaining 24 bones and 4 clips. The engine tested 1,237 poses, with an observed peak deviation of 0.6486% and a mean rest silhouette difference of 1.00% after rounding. A reduction in triangles of 87.7% corresponded to a file size reduction of 19.3%. Textures, clip data and other bytes still take space. These figures describe one input and preset.

### Matched baseline

For a compatible single-primitive character, export your candidate and run the following commands on the same pair.

```sh
./molde audit-motion original.glb reduced.glb --report motion.json --subdivisions 8 --threshold 0.65
./molde scene-compare original.glb reduced.glb --report controls.json --resolution 448 --threshold 0.65 --subdivisions 8
```

The controls use meshoptimizer with positions alone and with attributes. Both target the candidate's actual triangle count. They can miss the target. Report the achieved count and separate unmatched comparisons. Inspect individual views and the worst poses as well as mean errors. Keep the unmodified source for the next run.

## Rigid meshes

The static path can change connectivity and is unsuitable for transferring a skeleton. The mold experiment groups faces, fits suitable surfaces, builds patches with shared boundaries and refines them against the reference. The best choice depends on geometry. A large flat face with a clean outline can be compact. Noisy bevels, intersecting shells, dense UV cuts and thin walls can consume the budget. Analytic fits assume a compatible shape. Voxel and distance-field reconstruction can fill holes or merge nearby parts. Conventional QEM stays useful as a fast baseline, particularly on organic meshes.

```sh
./molde generate flange flange.glb --density 32
./molde compare flange.glb --methods mold,qem --budget 1200 --matched --out out/flange
```

Repeat on different shapes and densities. Check the actual counts and all rejection reasons. Choose candidates at equal triangle counts for quality comparisons, or at equal quality limits for count comparisons. Do not rank methods by the requested budget alone.

### Measurements

- **Distances.** The static evaluator samples both surfaces and measures nearest points on the opposite triangles. Sampled Hausdorff is the largest observed distance. Chamfer averages the two directional mean distances in linear units. Percentages use the original bounding-box diagonal. An optional subdivision-based bound can run out of work before resolving the threshold.
- **Silhouette.** The static path compares masks from nine fixed orthographic directions. The difference is 100 × (1 − intersection / union). Record raster resolution and the worst view. Small changes in a mask can hide shading errors.
- **Appearance and topology.** Review normals, material boundaries and textures. Check open edges, non-manifold geometry, components and intersections against the original. Interpret volume only for appropriate closed, oriented solids.
- **Performance.** Record input and output bytes, triangle and vertex counts, machine, build, settings and elapsed time. Triangle counts alone do not measure frame time, draw calls, overdraw, texture memory or device compatibility. Profile the target game separately.

## Background

Molde combines established methods and tests the combination on specific assets. The animated route builds on [quadric error metrics](https://www.cs.cmu.edu/~garland/quadrics/), [deformation-sensitive decimation](https://research.cs.wisc.edu/graphics/Gallery/DSD/) and [articulated mesh simplification](https://doi.org/10.1111/j.1467-8659.2009.01374.x). [meshoptimizer](https://meshoptimizer.org/) supplies the reference simplifier. The project makes no claim of a universal advantage over these techniques.

## Automatic budgets and optional texture resizing

The scene solver runs on CPU in native Rust and WebAssembly. Auto uses the existing constrained QEM collapse sequence. It starts as low as 0.1% subject to the face floor, locks and the local acceptance tests. It can undo and redo entire edge collapses by swapping changed triangle records. If a level fails and a larger one passes with the same locks, it can check up to four intermediate levels. It keeps an accepted candidate, including its measured errors. The search stops when the bracket is sufficiently small. Errors are sampled and need not be monotone. This is a bounded search with no guarantee of a global minimum. See [Progressive meshes](https://hhoppe.com/proj/pm/) for background.

The browser's optional screen-size setting tightens the per-primitive sampled rest threshold to the smaller of the configured percentage and 100 divided by the projected diagonal in pixels. It is an orthographic scale estimate. Close-ups, perspective and unseen poses may exceed the apparent one-pixel target. This control does not measure rendered color or detect every local artifact.

The conservative repacker keeps references from primitive attributes, indices, sparse morph targets, skin matrices and animation samplers. It skips pruning when extensions or opaque metadata may carry private references. The export check resolves the old and new accessors before comparing animation and skin data. No rig weights or animation keys are fitted or regenerated.

After motion verification, the optional texture pass filters supported embedded RGB JPEG and PNG images with longest side up to 4096 pixels. It averages color in linear light, renormalizes tangent-space normals and averages packed data channels separately. Images with alpha, conflicting roles or shared views are skipped. The pass reopens the encoded images, checks all packed views and accepts only smaller outputs. Re-encoding and resizing may blur details and create seams. Original maps remain the default. Motion checks on separate files assume the same images, so compare motion before opting into texture changes.

```sh
./molde scene original.glb auto.glb --auto --ratio 0.045 --error 0.4 --resolution 448 --frames 13 --refine-motion --motion-subdivisions 8 --reproject --uv-seam 2.25 --rebuild-flat --report auto.json
./molde scene auto.glb mobile.glb --ratio 1 --texture-limit 1024 --report textures.json
```

The second command leaves geometry unchanged. For the close-up preset, use the first command with an error of 0.13020833333333334 and add `--smooth-missing`. That option transfers angle-weighted normals from the original rigid mesh when appropriate. Existing normals, skins and morphs are excluded.
