"""Fresh process, alternating order, GNU time RSS, verify after each pair."""
import argparse
import hashlib
import json
from pathlib import Path
from statistics import median
import subprocess
import tempfile
from time import perf_counter

from compare import compare
from island import raster

parser = argparse.ArgumentParser()
parser.add_argument('size', type=int, default=512, nargs='?')
parser.add_argument('--runs', type=int, default=4)
args = parser.parse_args()
if args.size <= 0 or args.size % 128 or args.runs < 1:
    parser.error('positive multiple of 128 and at least one run required')
base = Path(tempfile.mkdtemp(prefix='worlds-', dir='target'))
print(base, flush=True)
source = base / 'heights.u8'
source.write_bytes(raster(args.size))
commands = {
    'java': ['java', '-Xmx4g', '-XX:ActiveProcessorCount=1', '-Djava.awt.headless=true',
             '-Dorg.pepsoft.worldpainter.threads=1', 'ExportWorld'],
    'rust': ['target/release/wp-export'],
}
runs = []
for i in range(args.runs):
    pair = {}
    for name in list(commands)[::1 if i%2 == 0 else -1]:
        dest = base / str(i) / name
        dest.mkdir(parents=True)
        stats = dest / 'time.txt'
        cmd = commands[name].copy()
        if name == 'java':
            cmd.insert(1, f'-Duser.home={dest.absolute()}/home')
        start = perf_counter()
        subprocess.run(['/usr/bin/time', '-f', '%M', '-o', stats, *cmd, source, dest], check=True)
        elapsed = perf_counter()-start
        pair[name] = dict(seconds=elapsed, peak_kib=int(stats.read_text()))
    compare(*(base / str(i) / name / 'Island' for name in commands), args.size)
    print('verified', i, pair, flush=True)
    runs.append(pair)
report = dict(side=args.size, chunks=(args.size//16)**2, runs=runs,
              sha256=hashlib.sha256(source.read_bytes()).hexdigest())
for name in commands:
    report[name] = {field: median(pair[name][field] for pair in runs)
                    for field in ('seconds', 'peak_kib')}
report['speedup'] = report['java']['seconds'] / report['rust']['seconds']
(base / 'results.json').write_text(json.dumps(report, indent=2)+'\n')
print(report['speedup'])
