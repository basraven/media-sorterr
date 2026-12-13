# Embedded semantic assets

These files are compiled into the optional `onnx` build so semantic analysis is
self-contained.

- `clip_vit_b32_vision_int8.onnx` — quantized OpenAI CLIP ViT-B/32 vision
  encoder from
  [Xenova/clip-vit-base-patch32](https://huggingface.co/Xenova/clip-vit-base-patch32)
  (`onnx/vision_model_int8.onnx`). CLIP is MIT-licensed.
- `clip_vit_b32_prompts.json` — L2-normalized text embeddings for the activity
  prompts used by the planner. Generated with the matching CLIP text encoder.

The model is optional: a default build without `--features onnx` does not include
these bytes. Users can override `inference.onnx_model_path` with a different
model; matching prompt embeddings can be supplied through
`inference.semantic_prompts_path`.
