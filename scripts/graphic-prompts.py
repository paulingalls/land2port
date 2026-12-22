"""Regenerate the graphic prompt embeddings from the Xenova CLIP export.

uv run --with onnxruntime --with 'tokenizers<0.23' --with numpy \
    scripts/graphic-prompts.py text_model_quantized.onnx tokenizer.json
"""

import argparse
from pathlib import Path

import numpy as np
import onnxruntime as ort
from tokenizers import Tokenizer

GRAPHICS = (
    "a news graphic with text",
    "a map with labels",
    "an infographic",
    "a title card with text on a plain background",
    "a screenshot of a document or web page",
    "a chart or diagram",
    "a presentation slide",
    "a quote displayed as text on screen",
)
SCENES = (
    "a photo of people",
    "a photo of a street",
    "a photo of a building",
    "a photo of a landscape",
    "a concert photo",
    "a close-up photo of an object",
    "a sports photo",
    "a photo of a crowd with banners and signs",
    "a blurry photo",
    "a dark photo",
)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("text_model")
    parser.add_argument("tokenizer")
    parser.add_argument("--output", type=Path, default=Path("src/graphic_prompts.bin"))
    args = parser.parse_args()

    tokenizer = Tokenizer.from_file(args.tokenizer)
    model = ort.InferenceSession(args.text_model, providers=["CPUExecutionProvider"])
    input_name = model.get_inputs()[0].name
    rows = []
    for prompt in GRAPHICS + SCENES:
        tokens = np.array([tokenizer.encode(prompt).ids], dtype=np.int64)
        embedding = model.run(None, {input_name: tokens})[0][0]
        rows.append(embedding / np.linalg.norm(embedding))
    args.output.write_bytes(np.asarray(rows, dtype="<f4").tobytes())


if __name__ == "__main__":
    main()
