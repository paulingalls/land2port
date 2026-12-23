# Model Weights — Third-Party Licenses

The **source code** of land2port is licensed under the MIT License (see `LICENSE`).

The **model weights** are NOT part of this repository. They are downloaded and
cached at runtime (see `src/config.rs` / usls `Hub`). The weights are the work
of third parties and remain under their own upstream licenses. Anyone who
downloads or redistributes these weights must comply with the license listed
below. In particular, the YOLO-derived weights carry copyleft
(AGPL-3.0 / GPL-3.0) obligations that can extend to services built around them.

| Object | Model(s) | Downloaded from | Upstream project | License |
|--------|----------|-----------------|------------------|---------|
| `face` | `yolov{6,8,10,11}{n,s,m,l}-face` | [`deepghs/yolo-face`](https://huggingface.co/deepghs/yolo-face) (ONNX exports) | [akanametov/yolo-face](https://github.com/akanametov/yolo-face) (YOLOv8/10/11 → Ultralytics; YOLOv6 → Meituan) | AGPL-3.0 (v8/10/11), GPL-3.0 (v6) |
| `head` | `v8-head-fp16` | [`jamjamjon/assets`](https://github.com/jamjamjon/assets/releases/tag/yolo) (usls default hub) | YOLOv8 (Ultralytics) | AGPL-3.0 |
| Face-following fallback | DEIMv2-Wholebody34 N, Made with DINOv3 | [Repackaged ONNX export](https://huggingface.co/paulingalls/deimv2-wholebody34-n-onnx) | [PINTO model zoo 472](https://github.com/PINTO0309/PINTO_model_zoo/tree/main/472_DEIMv2-Wholebody34) | [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0) and [DINOv3](https://github.com/facebookresearch/dinov3/blob/main/LICENSE.md) |
| `--keep-text` and `--prioritize-text` | PP-OCRv5 mobile detector | [usls hub](https://github.com/jamjamjon/assets/releases/tag/db), `db/ppocr-v5-mobile-fp16.onnx` | [PaddlePaddle PP-OCRv5_mobile_det](https://huggingface.co/PaddlePaddle/PP-OCRv5_mobile_det) | Apache-2.0 |
| Effective `--keep-text` | CLIP ViT-B/32 quantized image encoder (89 MB) | [Xenova CLIP ONNX export](https://huggingface.co/Xenova/clip-vit-base-patch32), `onnx/vision_model_quantized.onnx` | [OpenAI CLIP ViT-B/32](https://huggingface.co/openai/clip-vit-base-patch32) | MIT |

Notes:

- The [upstream Wholebody34 author](https://github.com/PINTO0309/PINTO_model_zoo/issues/497)
  confirms that the N weights were distilled from DINOv3. The DINOv3 license
  prohibits military, weapons, nuclear and espionage uses.
- usls resolves the Xenova export from `main`. The checked revision is
  `6b7c523703ae26e39be4b03774966f8571c7f523`.
- The `deepghs/yolo-face` repository additionally carries a "Model Distribution
  Disclaimer License"; the underlying Ultralytics/Meituan licenses still govern
  the weights themselves.
- **Commercial use** of the Ultralytics-derived weights without releasing your
  application under AGPL-3.0 requires an Ultralytics Enterprise License.

If you are the rights holder for any weight referenced here and want it removed
or re-attributed, please open an issue.
