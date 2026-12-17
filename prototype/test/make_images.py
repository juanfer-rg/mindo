"""Writes the numbered test images, config.json and colours.json to a folder."""
import json
import os
import sys

from PIL import Image, ImageDraw, ImageFont

out = os.path.abspath(sys.argv[1])
os.makedirs(out, exist_ok=True)
colours = [(220, 40, 40), (40, 180, 40), (50, 80, 230), (230, 200, 30), (200, 50, 200), (30, 200, 200),
           (240, 130, 30), (120, 70, 30), (150, 220, 120), (110, 50, 160), (240, 150, 180), (20, 90, 90)]
named = {str(i + 1): c for i, c in enumerate(colours)} | {'system': (128, 128, 128)}
for name, colour in named.items():
    image = Image.new('RGB', (1920, 1080), colour)
    ImageDraw.Draw(image).text((960, 540), name, font=ImageFont.load_default(400), anchor='mm', fill='white')
    image.save(f'{out}/{name}.png')
json.dump(named, open(f'{out}/colours.json', 'w'))
json.dump({'mode': 'combined', 'interval': 0,
           'images': [f'{out}/{i + 1}.png' for i in range(len(colours))]}, open(f'{out}/config.json', 'w'))
