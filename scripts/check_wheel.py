"""Remove builder-local SBOM identifiers without dropping dependency provenance."""
import base64
import csv
import hashlib
import io
import json
import sys
import zipfile
from pathlib import Path

root = Path(__file__).resolve().parents[1]
for wheel in Path(sys.argv[1]).glob('*.whl'):
    with zipfile.ZipFile(wheel) as archive:
        data = {entry.filename: archive.read(entry) for entry in archive.infolist()}
        entries = archive.infolist()
    name = next(key for key in data if key.endswith('.dist-info/RECORD'))
    record = io.StringIO()
    writer = csv.writer(record)
    for key, body in data.items():
        if key == name:
            continue
        if '.dist-info/sboms/' in key:
            body = body.replace(root.as_uri().encode(), b'file:///source/business-review-mcp')
            json.loads(body)
            data[key] = body
        if any(s in body for s in (str(root).encode(), str(Path.home()).encode(), b'/usr/lib/chatgpt/resources/codex')):
            raise SystemExit(f'Local path in {key}. Use --remap-path-prefix before building.')
        if '.dist-info/' not in key and not key.endswith(('.data/scripts/business-review-mcp','.data/scripts/business-review-mcp.exe')):
            raise SystemExit(f'unexpected file {key}')
        hashed = base64.urlsafe_b64encode(hashlib.sha256(body).digest()).rstrip(b'=').decode()
        writer.writerow([key,'sha256='+hashed,len(body)])
    writer.writerow([name,'',''])
    data[name] = record.getvalue().encode()
    tmp = wheel.with_suffix('.tmp')
    with zipfile.ZipFile(tmp,'w') as archive:
        for entry in entries:
            archive.writestr(entry,data[entry.filename])
    tmp.replace(wheel)
    print('Verified',wheel.name)
