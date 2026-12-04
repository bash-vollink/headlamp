"""Build the offline gazetteer (src-tauri/data/cities.tsv.gz, see data/README.md)
from GeoNames dumps (CC BY 4.0).
Usage: python3 -I scripts/build-gazetteer.py <geonames dir> <out file>
Output sections, tab separated:
  #country  CC  Name
  #admin1   CC.code  Name
  name  alt1|alt2  CC  admin1  lat  lon  population
"""
import sys, re, os
src, out = sys.argv[1], sys.argv[2]
ascii_word = re.compile(r"^[A-Za-z][A-Za-z .'-]{2,40}$")
lines = []
for l in open(os.path.join(src, 'countryInfo.txt'), encoding='utf-8'):
    if l.startswith('#'): continue
    f = l.rstrip('\n').split('\t')
    if len(f) > 4: lines.append(f'#country\t{f[0]}\t{f[4]}')
for l in open(os.path.join(src, 'admin1CodesASCII.txt'), encoding='utf-8'):
    f = l.rstrip('\n').split('\t')
    if len(f) >= 3: lines.append(f'#admin1\t{f[0]}\t{f[2]}')
rows = []
for l in open(os.path.join(src, 'cities5000.txt'), encoding='utf-8'):
    f = l.rstrip('\n').split('\t')
    name, asciin, alts = f[1], f[2], f[3]
    seen = {name.lower(), asciin.lower()}
    keep = []
    if asciin.lower() != name.lower(): keep.append(asciin)
    for a in alts.split(','):
        if len(keep) >= 5: break
        if ascii_word.match(a) and a.lower() not in seen and a != a.lower():
            seen.add(a.lower()); keep.append(a)
    lat, lon = float(f[4]), float(f[5])
    rows.append((int(f[14] or 0), f'{name}\t{"|".join(keep)}\t{f[8]}\t{f[10]}\t{lat:.4f}\t{lon:.4f}\t{f[14] or 0}'))
rows.sort(key=lambda r: -r[0])
lines += [r[1] for r in rows]
open(out, 'w', encoding='utf-8').write('\n'.join(lines) + '\n')
print(len(rows), 'cities', os.path.getsize(out), 'bytes')
