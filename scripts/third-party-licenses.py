#!/usr/bin/env python3
"""Writes the licenses of the libraries that the programs include."""
import json
import re
import subprocess
from pathlib import Path

metadata = json.loads(subprocess.check_output(
    ['cargo', 'metadata', '--format-version', '1', '--locked',
     '--filter-platform', 'x86_64-unknown-linux-gnu']))
packages = {package['id']: package for package in metadata['packages']}
nodes = {node['id']: node for node in metadata['resolve']['nodes']}

# Only what ends up in the programs: not the tools for building and testing.
included, pending = set(), list(metadata['workspace_members'])
while pending:
    current = pending.pop()
    if current in included:
        continue
    included.add(current)
    pending += [dep['pkg'] for dep in nodes[current]['deps']
                if any(kind['kind'] is None for kind in dep['dep_kinds'])]
included -= set(metadata['workspace_members'])

texts = {}
print('Mindo includes these Rust libraries. The texts of their licenses follow.\n')
for package in sorted((packages[i] for i in included), key=lambda p: (p['name'], p['version'])):
    name = f'{package["name"]} {package["version"]}'
    files = sorted(path for path in Path(package['manifest_path']).parent.iterdir()
                   if path.is_file() and re.match(r'(?i)(un)?licen[sc]e|copying|copyright|notice', path.name))
    print(f'{name}: {package["license"]}' + ('' if files else ' (it comes without the text)'))
    if not files:
        print(f'    {", ".join(package["authors"]) or "no authors given"}; {package["repository"]}')
    for path in files:
        text = path.read_text(errors='replace').strip()
        texts.setdefault(text, []).append(name)
for text, users in texts.items():
    print('\n' + '=' * 78, ', '.join(users), '-' * 78, text, sep='\n')
