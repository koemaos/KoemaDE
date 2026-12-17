#!/bin/sh
# Makes the two packages (Firefox, Chromium) from this folder into the folder given: `./empacotar.sh DESTINO`.
# The zips are deterministic: same files, same order, fixed dates, so the same source gives the same bytes.
# The source manifest names both kinds of background script so that this folder loads as it is in either
# browser; each package keeps only its own key (and Chromium's drops the Firefox-only settings).
set -eu
[ $# -eq 1 ] || { echo "uso: $0 DESTINO" >&2; exit 2; }
cd "$(dirname "$0")"
mkdir -p "$1"
python3 -I - "$1" <<'PY'
import json, os, sys, zipfile

dest = sys.argv[1]
manifest = json.load(open('manifest.json', encoding='utf-8'))
version = manifest['version']

def files():
    for top in ('_locales', 'icones', 'src'):
        for base, dirs, names in os.walk(top):
            dirs.sort()
            for n in sorted(names):
                yield os.path.join(base, n)

def tailored(kind):
    m = json.loads(json.dumps(manifest))
    if kind == 'firefox':
        del m['background']['service_worker']
        del m['minimum_chrome_version']
    else:
        del m['background']['scripts']
        del m['browser_specific_settings']
    return json.dumps(m, indent=2, ensure_ascii=False) + '\n'

for kind in ('firefox', 'chromium'):
    path = os.path.join(dest, f'loja-koemaos-{kind}-{version}.zip')
    with zipfile.ZipFile(path, 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        def add(name, data):
            i = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            i.compress_type = zipfile.ZIP_DEFLATED
            i.external_attr = 0o644 << 16
            z.writestr(i, data, compresslevel=9)
        add('manifest.json', tailored(kind))
        for f in sorted(files()):
            add(f, open(f, 'rb').read())
    print(path)
PY
