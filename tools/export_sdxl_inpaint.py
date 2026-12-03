"""Export SDXL inpainting (diffusers fp16 weights) to ONNX for ImageStudio.

Usage: python tools/export_sdxl_inpaint.py <src_dir> <vae_fix_dir> <out_dir> <tmp_dir>

Produces in <out_dir>:
  text_encoder/model.onnx    fp32 (CPU)  input_ids[1,77] i32 -> hidden[1,77,768]   (penultimate layer)
  text_encoder_2/model.onnx  fp32 (CPU)  input_ids[1,77] i32 -> hidden[1,77,1280], pooled[1,1280]
  unet/model.onnx (+ .data)  fp16 (GPU)  sample[B,9,128,128], timestep[B], ehs[B,77,2048], text_embeds[B,1280], time_ids[B,6] -> out_sample
  vae_encoder/model.onnx     fp16 (GPU)  sample[1,3,1024,1024] -> latent (mean, unscaled)
  vae_decoder/model.onnx     fp16 (GPU)  latent[1,4,128,128] -> sample
  tokenizer/, tokenizer_2/   copied
"""
import os
import shutil
import sys

import onnx
import torch
from diffusers import AutoencoderKL, UNet2DConditionModel
from transformers import CLIPTextModel, CLIPTextModelWithProjection

src, vae_dir, out, tmp = sys.argv[1:5]
os.makedirs(out, exist_ok=True)
os.makedirs(tmp, exist_ok=True)
OPSET = 17


def export(model, args, names_in, names_out, path, dyn=None):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with torch.no_grad():
        torch.onnx.export(model, args, path, input_names=names_in, output_names=names_out,
                          opset_version=OPSET, dynamic_axes=dyn, do_constant_folding=True, dynamo=False)


def to_fp16(src_path, dst_path, kind):
    """fp32 graph -> ORT-optimized fp16 graph (same path Microsoft uses for SD on DirectML)."""
    from onnxruntime.transformers.optimizer import optimize_model
    from onnxruntime.transformers.fusion_options import FusionOptions
    opts = FusionOptions(kind)
    opts.enable_packed_kv = False
    opts.enable_packed_qkv = False
    opts.enable_bias_add = False
    opts.enable_group_norm = False  # keep plain ops: DirectML-friendly
    opts.enable_skip_group_norm = False
    opts.enable_bias_splitgelu = False
    # needs: venv onnxruntime/transformers/fusion_attention_unet.py patched (int(num_heads) -> numpy 2 fix)
    om = optimize_model(src_path, model_type=kind, opt_level=0, optimization_options=opts, use_gpu=True)
    om.convert_float_to_float16(keep_io_types=False)
    m = om.model
    # Resize scales must stay float32
    from onnx import numpy_helper
    consts = {n.output[0]: n for n in m.graph.node if n.op_type == "Constant"}
    inits = {i.name: i for i in m.graph.initializer}
    for n in m.graph.node:
        if n.op_type == "Resize" and len(n.input) > 2 and n.input[2]:
            name = n.input[2]
            if name in consts:
                a = consts[name].attribute[0]
                if a.t.data_type == onnx.TensorProto.FLOAT16:
                    a.t.CopyFrom(numpy_helper.from_array(numpy_helper.to_array(a.t).astype("float32"), a.t.name))
            elif name in inits and inits[name].data_type == onnx.TensorProto.FLOAT16:
                inits[name].CopyFrom(numpy_helper.from_array(numpy_helper.to_array(inits[name]).astype("float32"), name))
    os.makedirs(os.path.dirname(dst_path), exist_ok=True)
    onnx.save(m, dst_path, save_as_external_data=True, all_tensors_to_one_file=True,
              location=os.path.basename(dst_path) + ".data", size_threshold=1024)


class TE1(torch.nn.Module):
    def __init__(self, m):
        super().__init__()
        self.m = m

    def forward(self, ids):
        o = self.m(ids.long(), output_hidden_states=True)
        return o.hidden_states[-2]


class TE2(torch.nn.Module):
    def __init__(self, m):
        super().__init__()
        self.m = m

    def forward(self, ids):
        o = self.m(ids.long(), output_hidden_states=True)
        return o.hidden_states[-2], o.text_embeds


ids = torch.zeros(1, 77, dtype=torch.int32)
step = sys.argv[5] if len(sys.argv) > 5 else "all"

if step in ("all", "te"):
    print("text_encoder", flush=True)
    te = CLIPTextModel.from_pretrained(src, subfolder="text_encoder", variant="fp16", torch_dtype=torch.float32).eval()
    export(TE1(te), (ids,), ["input_ids"], ["hidden"], f"{out}/text_encoder/model.onnx")
    del te
    print("text_encoder_2", flush=True)
    te2 = CLIPTextModelWithProjection.from_pretrained(src, subfolder="text_encoder_2", variant="fp16", torch_dtype=torch.float32).eval()
    p = f"{tmp}/te2/model.onnx"
    export(TE2(te2), (ids,), ["input_ids"], ["hidden", "pooled"], p)
    del te2
    m = onnx.load(p)
    os.makedirs(f"{out}/text_encoder_2", exist_ok=True)
    onnx.save(m, f"{out}/text_encoder_2/model.onnx", save_as_external_data=True, all_tensors_to_one_file=True,
              location="model.onnx.data", size_threshold=1024)
    for t in ("tokenizer", "tokenizer_2"):
        shutil.copytree(f"{src}/{t}", f"{out}/{t}", dirs_exist_ok=True)

if step in ("all", "vae"):
    print("vae", flush=True)
    torch.set_grad_enabled(False)
    vae = AutoencoderKL.from_pretrained(vae_dir, torch_dtype=torch.float32).eval()

    class Enc(torch.nn.Module):
        def __init__(self):
            super().__init__()
            self.vae = vae

        def forward(self, x):
            return self.vae.encode(x).latent_dist.mean

    class Dec(torch.nn.Module):
        def __init__(self):
            super().__init__()
            self.vae = vae

        def forward(self, z):
            return self.vae.decode(z).sample

    export(Enc(), (torch.zeros(1, 3, 1024, 1024),), ["sample"], ["latent"], f"{tmp}/vae_enc/model.onnx",
           {"sample": {2: "H", 3: "W"}, "latent": {2: "h", 3: "w"}})
    to_fp16(f"{tmp}/vae_enc/model.onnx", f"{out}/vae_encoder/model.onnx", "vae")
    export(Dec(), (torch.zeros(1, 4, 128, 128),), ["latent"], ["sample"], f"{tmp}/vae_dec/model.onnx",
           {"latent": {2: "h", 3: "w"}, "sample": {2: "H", 3: "W"}})
    to_fp16(f"{tmp}/vae_dec/model.onnx", f"{out}/vae_decoder/model.onnx", "vae")
    del vae

if step == "unet16":  # convert an existing fp32 export only
    to_fp16(f"{tmp}/unet/model.onnx", f"{out}/unet/model.onnx", "unet")

if step in ("all", "unet"):
    print("unet", flush=True)
    unet = UNet2DConditionModel.from_pretrained(src, subfolder="unet", variant="fp16", torch_dtype=torch.float32).eval()

    class U(torch.nn.Module):
        def __init__(self):
            super().__init__()
            self.unet = unet

        def forward(self, sample, timestep, ehs, text_embeds, time_ids):
            return self.unet(sample, timestep, ehs,
                        added_cond_kwargs={"text_embeds": text_embeds, "time_ids": time_ids},
                        return_dict=False)[0]

    B = 1
    h = torch.float32
    args = (torch.randn(B, 9, 128, 128, dtype=h), torch.tensor([500.0] * B, dtype=h), torch.randn(B, 77, 2048, dtype=h),
            torch.randn(B, 1280, dtype=h), torch.tensor([[1024.0, 1024, 0, 0, 1024, 1024]] * B, dtype=h))
    dyn = {n: {0: "b"} for n in ["sample", "timestep", "ehs", "text_embeds", "time_ids", "out_sample"]}
    dyn["sample"] = {0: "b", 2: "h", 3: "w"}
    dyn["out_sample"] = {0: "b", 2: "h", 3: "w"}
    p = f"{tmp}/unet/model.onnx"
    export(U(), args, ["sample", "timestep", "ehs", "text_embeds", "time_ids"], ["out_sample"], p, dyn)
    del unet
    to_fp16(p, f"{out}/unet/model.onnx", "unet")
print("done", flush=True)
