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
