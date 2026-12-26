"""Private worker for preprocess-textures. Rust supplies RGB batches."""
import hashlib
import http.client
import io
import subprocess
import tempfile
import urllib.request
import os
from pathlib import Path
import shutil
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont
import torch

from torch.nn import functional as F

# OpenModelDB release checksums. Keep checkpoints and generated game art in local/.
FILES = {
    'sgi': ('https://drive.usercontent.google.com/download?id=1kNSz5f2_krdlsJ700DwH78OEPYkkcjW5&export=download&confirm=t',
            'd6745bf5e30f5387b605a44eaa72b5e26585d145f516a9b377788b9c633eec58'),
    'riven': ('https://objectstorage.us-phoenix-1.oraclecloud.com/n/ax6ygfvpvzka/b/open-modeldb-files/o/4x-FSDedither-Riven.pth',
              '712f18baca9bcc09cd30f4ba8a524d66d0960ea72e2fe33f939e190cdc27745d'),
    'remacri': ('https://huggingface.co/FacehugmanIII/4x_foolhardy_Remacri/resolve/main/4x_foolhardy_Remacri.pth?download=true',
                'e1a73bd89c2da1ae494774746398689048b5a892bd9653e146713f9df8bca86a'),
    'forest': ('https://drive.usercontent.google.com/download?id=12fR-pWw6YL2ZbS6EDvrAeOVoQHWkWl5L&export=download&confirm=t',
               'db42f41080908a394e9523f0ccce9013f06db82c0321f6e00c7b60213333f092'),
    'rebout': ('https://drive.usercontent.google.com/download?id=1WXJQzqVGTKaX_8_Ma1hJ45W5nUkZBGFu&export=download&confirm=t',
               'c36a14ddb51ae094324a53b67c345da2d6b6bbf6a2249726056d5b94bdedab05'),
}


def unpack_forest(data):
    # The published digest covers the checkpoint inside the archive.
    if hashlib.sha256(data).hexdigest() != '2bf82e7e3353bd11bea707cf11016d8974a4be3c23716fbfb13efcb7887f841a':
        raise ValueError('Unexpected Forest archive')
    return subprocess.run(['tar', '-xOf', '-', '4x_forest_textures_160k.pth'],
                          input=data, stdout=subprocess.PIPE, check=True).stdout


def load_extra(name, root, override=None):
    import spandrel
    url, digest = FILES[name]
    path = Path(override) if override else root / (name + '.pth')
    if override and not path.is_file():
        raise FileNotFoundError(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    if not path.exists():
        with urllib.request.urlopen(url, timeout=90) as response:
            data = response.read(150_000_000)
        if name == 'forest' and data.startswith(b'Rar!'):
            data = unpack_forest(data)
        if hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f'Bad download for {name}')
        with tempfile.TemporaryDirectory(dir=root) as tmp:
            part = Path(tmp) / path.name
            part.write_bytes(data)
            part.replace(path)
    if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
        raise ValueError(f'Unexpected checkpoint at {path}')
    model = spandrel.ModelLoader().load_from_file(path).eval()
    if model.scale != 4:
        raise ValueError(f'Expected a 4x checkpoint for {name}')
    if torch.backends.mps.is_available():
        model.to('mps')
        if model.supports_half:
            model.half()
    return model


MODELS = {
    'x4plus': ('v0.1.0', 'RealESRGAN_x4plus.pth', 23,
               '4fa0d38905f75ac06eb49a7951b426670021be3018265fd191d2125df9d682f1'),
    'anime-6b': ('v0.2.2.4', 'RealESRGAN_x4plus_anime_6B.pth', 6,
                 'f872d837d3c90ed2e05227bed711af5671a6fd1c9f7d7e91c911a61f155e99da'),
    'realesr-animevideov3': ('v0.2.5.0', 'realesr-animevideov3.pth', 0,
                            'b8a8376811077954d82ca3fcf476f1ac3da3e8a68a4f4d71363008000a18b75d'),
}


def checkpoint(root, override, model):
    version, filename, blocks, digest = MODELS[model]
    path = Path(override) if override else root / filename
    download = not override and not path.exists()
    if download:
        url = f'https://github.com/xinntao/Real-ESRGAN/releases/download/{version}/{filename}'
        print(f'Downloading {url}', flush=True)
        try:
            with urllib.request.urlopen(url, timeout=90) as response:
                data = response.read(70_000_000)
        except (OSError, http.client.HTTPException) as error:
            sys.exit(f'Cannot download {filename}: {error}. Retry or pass --weights FILE.')
    else:
        try:
            data = path.read_bytes()
        except OSError as error:
            sys.exit(f'Cannot read {path}: {error}. Supply {filename} with --weights.')
    if hashlib.sha256(data).hexdigest() != digest:
        remedy = ('Retry the download.' if download else
                  'Check --weights.' if override else f'Remove {path} and retry.')
        sys.exit(f'SHA-256 mismatch for {filename}. {remedy}')
    if download:
        root.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=root) as tmp:
            part = Path(tmp) / filename
            part.write_bytes(data)
            part.replace(path)
    params = torch.load(io.BytesIO(data), map_location='cpu', weights_only=True)
    return params['params_ema' if blocks else 'params'], blocks


def predict(weights, blocks, x):
    def conv(name, value):
        return F.conv2d(value, weights[name + '.weight'], weights[name + '.bias'], padding=1)

    def activate(value):
        return F.leaky_relu(value, 0.2)

    if not blocks:
        base = F.interpolate(x, scale_factor=4, mode='nearest')
        for layer in range(0, 34, 2):
            x = F.prelu(conv(f'body.{layer}', x), weights[f'body.{layer + 1}.weight'])
        return base + F.pixel_shuffle(conv('body.34', x), 4)

    first = x = conv('conv_first', x)
    for block in range(blocks):
        start = x
        for dense in range(1, 4):
            prefix = f'body.{block}.rdb{dense}.conv'
            features = x
            for i in range(1, 5):
                extra = activate(conv(prefix + str(i), features))
                features = torch.cat((features, extra), dim=1)
            x = x + 0.2 * conv(prefix + '5', features)
        x = start + 0.2 * x
    x = first + conv('conv_body', x)
    for stage in ('conv_up1', 'conv_up2'):
        x = activate(conv(stage, F.interpolate(x, scale_factor=2, mode='nearest')))
    return conv('conv_last', activate(conv('conv_hr', x)))


SCENES = [
    ('castle', 'Royal Palace', 'ABJ3', '64,65', 1.8, 895, 575),
    ('royal-gardens-wide', 'Royal Gardens', 'ABh1', '64,64', 0.8, 915, 627),
    ('day', 'Day of Reckoning', 'QU06', None, 1.35, 850, 463),
    ('bazaar', 'Magic Bazaar', 'ABl3', '64,64', 1, 905, 562),
    ('wizards', 'Wizards Guild', 'ABY3', '64,64', 1, 901, 531),
]


def preview(root, binary, render, caption, scale):
    root.mkdir(parents=True, exist_ok=True)
    sheet = Image.new('RGB', (2016, 4096), '#10171e')
    draw = ImageDraw.Draw(sheet)
    title = ImageFont.load_default(size=38)
    label = ImageFont.load_default(size=30)
    draw.text((40, 30), 'Original', '#ffffff', title)
    draw.text((1016, 34), caption, '#a8e3d2', label)
    for index, (name, description, code, look, zoom, x, y) in enumerate(SCENES):
        path = root / f'{name}.png'
        if not path.exists():
            args = [binary, path, '--size', '1536x1200', '--frames', '8',
                    '--view-upscale', 'sharp-sprite', '--zoom', str(zoom)]
            if look:
                scene = root / f'{name}-preview-{os.getpid()}.toml'
                spec = f'version = 1\nmap = {{ flat = {{ side = 128 }} }}\n[[unit]]\ncode = "{code}"\nat = [64,64]\n'
                if code != 'ABJ3':
                    spec += '[[unit]]\ncode = "ABJ1"\nat = [44,44]\n'
                scene.write_text(spec)
                args.extend(['--scene', scene, '--look', look])
            else:
                args.extend(['--quest', code, '--seed', '7'])
            try:
                # Use the same isolated screenshot helper as the checkout.
                with tempfile.TemporaryDirectory() as tmp:
                    tools = Path(tmp) / 'tools'
                    tools.mkdir()
                    script = tools / 'shot.sh'
                    script.write_text(os.environ['OPENREGENT_SHOT_SCRIPT'])
                    env = dict(os.environ, SHOT_HOME=str(Path(tmp) / 'home'))
                    try:
                        subprocess.run(['bash', script, *args], env=env, check=True)
                    except (OSError, subprocess.CalledProcessError) as error:
                        sys.exit(f'Cannot capture {name}. Check preview dependencies and {path}.log ({error}).')
            finally:
                if look:
                    scene.unlink(missing_ok=True)
        with Image.open(path) as image:
            crop = image.convert('RGB').crop((x-136, y-106, x+136, y+106))
        before = crop.crop((16, 16, 256, 196))
        after = next(render(np.array(crop)[None])).crop(tuple(v*scale for v in (16, 16, 256, 196)))
        top = 96 + index * 796
        draw.text((40, top), description, '#cdd5de', label)
        for left, frame in [(40, before), (1016, after)]:
            sheet.paste(frame.resize((960, 720), Image.Resampling.NEAREST), (left, top+48))
        print(description, flush=True)
    sheet.save('preview.png')
    print(Path('preview.png').resolve())


@torch.inference_mode()
def main():
    _, cache, override, recipe, target, count, *progress = sys.argv
    scale, model, strength, passes, sharp = recipe.split()
    scale, strength, passes, sharp = map(int, (scale, strength, passes, sharp))
    metal = torch.backends.mps.is_available()
    dtype = torch.float16 if metal else torch.float32
    if model in FILES:
        descriptor = load_extra(model, Path(cache), override)
        dtype = descriptor.dtype
        # Apply strength before clipping, just like the comparison tool.
        infer = descriptor.model
    else:
        weights, blocks = checkpoint(Path(cache), override, model)
        if metal:
            weights = {k: v.to('mps', dtype=dtype) for k, v in weights.items()}

        def infer(rgb):
            return predict(weights, blocks, rgb)

    caption = f'{model}  /  {strength}%  /  {scale}x  /  passes {passes}  /  sharpen {sharp}%'
    print(caption, 'Metal' if metal else 'CPU', dtype, flush=True)

    def render(array):
        rgb = torch.from_numpy(array).permute(0, 3, 1, 2) / 255
        if metal:
            rgb = rgb.to('mps', dtype=dtype)
        result = infer(rgb)
        if passes == 2:
            result = infer(F.avg_pool2d(result.clamp_(0, 1), 4))
        if strength != 100:
            base = F.interpolate(rgb, scale_factor=4, mode='nearest')
            result = base + (result - base) * (strength / 100)
        result.clamp_(0, 1)
        if scale == 2:
            result = F.avg_pool2d(result, 2)
        pixels = result.mul_(255).round_().byte().permute(0, 2, 3, 1).cpu().numpy()
        for pixel in pixels:
            image = Image.fromarray(pixel)
            if sharp:
                image = image.filter(ImageFilter.UnsharpMask(radius=scale/2, percent=sharp, threshold=2))
            yield image

    if target == '--preview':
        return preview(Path(cache).parent / 'preview-v1', count, render, caption, scale)
    label, *counters = progress
    before, total, category_pixels, completed = map(int, counters)
    last = -1

    def report():
        nonlocal last
        percent = 100 * completed // category_pixels
        if percent != last:
            overall = before + completed
            print(f'Overall {overall}/{total} px ({100*overall/total:.1f}%) · '
                  f'{label} {completed}/{category_pixels} px ({percent}%)', flush=True)
            last = percent

    report()
    directory = Path(target)
    stream = sys.stdin.buffer
    done = 0
    for line in stream:
        width, height, *names = line.decode('ascii').split()
        w, h = int(width), int(height)
        if shutil.disk_usage(directory).free < 1024**3:
            raise OSError('Less than 1 GiB free. Free disk space and rerun to resume.')
        raw = stream.read(len(names) * w * h * 3)
        array = np.frombuffer(bytearray(raw), dtype=np.uint8).reshape(len(names), h, w, 3)
        for name, image in zip(names, render(array), strict=True):
            path = directory / name
            tmp = path.with_suffix(f'.{os.getpid()}.part')
            try:
                image.save(tmp, format='PNG', compress_level=3)
                tmp.replace(path)
            finally:
                tmp.unlink(missing_ok=True)
        done += len(names)
        if metal and done % 32 < len(names):
            torch.mps.empty_cache()
        completed += w * h * len(names)
        report()
    if done != int(count) or completed != category_pixels:
        raise RuntimeError(f'Incomplete transfer: {done} of {count} textures')
    print(f'{done} generated', flush=True)


if __name__ == '__main__':
    try:
        main()
    except (OSError, RuntimeError) as error:
        sys.exit(f'Texture preprocessing failed: {error}')
