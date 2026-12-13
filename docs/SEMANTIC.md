# Semantic analysis and archive learning

media-sorterr uses three layers of visual evidence, in increasing cost and
semantic power:

1. **Heuristic features** — brightness, saturation, edge density, colour balance.
   Always available, very cheap, useful for broad hints (`night`, `indoor`).
2. **Scene signature** — a 48-float 4×4 YCbCr layout computed for every image (and
   for optional FFmpeg video frames). Good at “different room / different place”.
3. **Semantic embedding** — optional local ONNX or remote-worker output. A CLIP
   image encoder gives a 512-dimensional vector and zero-shot labels such as
   `Birthday party`, `Playground`, `Roof work`, or `Paperwork`.

The layers are additive: a heuristic-only build still groups by time, GPS, and
scene changes. An ONNX build also uses semantic embeddings for grouping and
archive-label learning.

## Enable local ONNX (CPU)

Local ONNX is an optional build feature. It uses `tract-onnx`, a pure-Rust
runtime, so default release binaries remain dependency-free. The local backend is
CPU-only. Use `inference.backend=remote` for a GPU worker.

```bash
cargo build --release --features onnx
```

The embedded encoder and prompt embeddings are CLIP ViT-B/32. The `onnx`
feature therefore adds the quantized image encoder to the binary (about 85 MB);
default builds without the feature are unchanged. On first use the encoder bytes
are materialized in the system temp directory, because tract’s file loader is the
reliable path for this quantized graph; no network access or model download is
involved. If you prefer a different model, point `onnx_model_path` at it and
provide matching prompt embeddings (or set `semantic_prompts_path = "off"`). If
the export uses an external `.onnx.data` file, keep it next to the `.onnx` file.

Configure it:

```toml
[inference]
backend = "onnx"
visual_analysis = true
onnx_model_path = ""                # empty = embedded CLIP ViT-B/32
semantic_prompts_path = ""          # bundled CLIP ViT-B/32 prompts
onnx_mean = [0.48145466, 0.4578275, 0.40821073]
onnx_std = [0.26862954, 0.26130258, 0.27577711]
onnx_resize_shortest = 224
onnx_top_k = 5
semantic_min_similarity = 0.22
semantic_logit_scale = 100.0
```

`semantic_prompts_path = ""` uses the bundled prompt embeddings. If you use a
different embedding model, generate a matching prompt file (an array of
`{ "label", "embedding" }` entries, or `{ "prompt", "embedding" }`) or set it to
`"off"` to keep embeddings for grouping and archive matching without zero-shot
labels.

The backend reads the model’s input and output shapes. It expects a single NCHW
image input and a `[1, N]` output. If `N` matches `onnx_labels_path`, it maps
ImageNet-style class names to activity labels. Otherwise `N` is treated as an
embedding.

For an ImageNet-style classifier, set `onnx_mean`/`onnx_std` to the model’s
preprocessing (often `0.5`/`0.5`) and download its label list as one label per
line. CLIP prompt labels are usually more useful for event names than ImageNet
object classes.

## Grouping with semantic embeddings

When both adjacent items have an embedding, clustering uses cosine distance:

| Setting | Default | Meaning |
| --- | --- | --- |
| `clustering.semantic_split_threshold` | `0.25` | Split when cosine distance exceeds this. |
| `clustering.semantic_bridge_threshold` | `0.10` | Allow a longer gap when embeddings are very close. |
| `clustering.visual_min_gap_seconds` | `300` | Rapid bursts stay together. |

If either item lacks an embedding, the 4×4 scene signature is used instead.
`clustering.visual_grouping = false` disables both visual and semantic splits.

## Learn event names from the archive

The archive already contains the user’s manual event names as folder names. With
`[archive_learning]` enabled, media-sorterr samples a few representative files
per folder, stores their embeddings in `<work_dir>/archive-labels.json`, and votes
for a folder label when a new cluster resembles it.

```toml
[archive_learning]
enabled = true
max_samples_per_folder = 3
max_index_per_run = 300
min_embedding_similarity = 0.70
allow_scene_signature_fallback = false
min_votes = 2
min_coverage = 0.5
override_geocoded = false
```

- Semantic embeddings are preferred. Scene-signature fallback is off by default
  because coarse signatures can confuse similar-looking places.
- Generic app-generated labels (`Morning photos`, `At home`, `Daytime video`, …)
  are ignored so learning does not reinforce placeholders.
- The first run is bounded by `max_index_per_run`; remaining folders are sampled
  on later runs.
- Learned labels use `ValueSource::ArchiveLabel` and show the matching folder,
  vote count, and average similarity in the review UI.
- The cache is local and can be deleted at any time; it is rebuilt from the
  archive.
- Manual labels applied during review become folder names when the batch runs, so
  the next archive scan can learn them automatically.

## Privacy and performance

- Local ONNX keeps images on the machine. Only the model file is external.
- The remote worker receives paths and ids, not image bytes; it must share the
  media storage. See `docs/ARCHITECTURE.md`.
- Semantic inference is the expensive part. `inference.video_frames = 0` (the
  default) keeps videos metadata-only and avoids an FFmpeg dependency; set it to
  `1`+ only if FFmpeg is installed. Archive learning is bounded and incremental.
- The bundled prompt file is under 1 MB. Model files are user-managed and ignored
  by git (`*.onnx`, `*.onnx.data`).

## Limitations

- CLIP zero-shot labels are good at broad scenes and activities, not named people
  or specific places.
- The ImageNet classification path is object-centric; CLIP prompts are usually
  more useful for events.
- Local GPU execution providers are not implemented in the pure-Rust backend.
- Archive learning depends on the archive already containing meaningful folder
  names. It does not invent labels from scratch.
