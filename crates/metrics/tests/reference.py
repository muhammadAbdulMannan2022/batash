"""Prints the expected values used in quality.rs.

Needs numpy, scikit-image, torch and pytorch-msssim. The images come from
integer formulas so that Rust and Python build exactly the same pixels.
"""

import numpy as np
import torch
from pytorch_msssim import ms_ssim
from skimage.metrics import peak_signal_noise_ratio, structural_similarity

W, H = 208, 176  # divisible by 16, so every MS-SSIM scale has an even size
y, x = np.mgrid[0:H, 0:W].astype(np.int64)
ref = np.stack(
    [(x * x + 3 * y * y) // 256 % 256, (x + y) * 255 // (W + H - 2), 17 * ((x // 8 + y // 8) % 12)],
    axis=-1,
)


def luma(img):
    return img @ np.array([0.299, 0.587, 0.114]) / 255.0


def noise(n):
    return np.clip(ref + ((x * 31 + y * 17) % (2 * n + 1) - n)[..., None], 0, 255)


def shade():
    return np.clip(ref * 3 // 4 + 20, 0, 255)


# The library's own window is float32, which shifts results by about 1e-6.
offsets = torch.arange(11, dtype=torch.float64) - 5
window = torch.exp(-(offsets**2) / (2 * 1.5**2))
window = (window / window.sum())[None, None, None]


def tensor(plane):
    return torch.from_numpy(plane)[None, None]


for name, img in [("noise 3", noise(3)), ("noise 40", noise(40)), ("shade", shade())]:
    a, b = luma(ref), luma(img)
    psnr = peak_signal_noise_ratio(ref / 255.0, img / 255.0, data_range=1.0)
    ssim = structural_similarity(
        a, b, gaussian_weights=True, sigma=1.5, use_sample_covariance=False, data_range=1.0
    )
    msssim = ms_ssim(tensor(a), tensor(b), data_range=1.0, win=window).item()
    print(f"{name}: psnr={psnr:.10f} ssim={ssim:.10f} ms_ssim={msssim:.10f}")
