"""Check the typed example and generated schema without a Python YAML parser."""
import json
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
CRATE = ROOT / 'crates/moe-next'
BINARY = ROOT / 'target/debug' / ('moe-next.exe' if os.name == 'nt' else 'moe-next')
schema = json.loads(subprocess.check_output([BINARY, '--print-schema']))
if schema != json.loads((CRATE / 'config.schema.json').read_text(encoding='utf-8')):
    raise SystemExit('config.schema.json is stale')
openapi = json.loads(subprocess.check_output([BINARY, '--print-openapi']))
if openapi != json.loads((CRATE / 'admin.openapi.json').read_text(encoding='utf-8')):
    raise SystemExit('admin.openapi.json is stale')
public_openapi = json.loads(subprocess.check_output([BINARY, '--print-public-openapi']))
if public_openapi != json.loads((CRATE / 'public.openapi.json').read_text(encoding='utf-8')):
    raise SystemExit('public.openapi.json is stale')
with tempfile.TemporaryDirectory() as tmp:
    file = Path(tmp) / 'config.yml'
    sample = (CRATE / 'config.example.yml').read_text(encoding='utf-8')
    file.write_text(sample, encoding='utf-8')
    env = {k: v for k, v in os.environ.items() if not k.startswith('MOE_NEXT_')}
    subprocess.run([BINARY, '--check-config'], cwd=tmp, env=env, check=True)
    for bad in ['0', '65536', 'nope']:
        check = subprocess.run([BINARY, '--check-config'], cwd=tmp,
                               env=dict(env, MOE_NEXT_PUBLIC__PORT=bad), capture_output=True)
        if not check.returncode:
            raise SystemExit('accepted invalid port')
    for bad in ['sqlite://', 'postgres://', 'mysql://invalid/registry']:
        check = subprocess.run([BINARY, '--check-config'], cwd=tmp,
                               env=dict(env, MOE_NEXT_DATABASE=bad), capture_output=True)
        if not check.returncode:
            raise SystemExit('accepted invalid database URL')
    file.write_text(sample + '\nunknown: true\n', encoding='utf-8')
    if not subprocess.run([BINARY, '--check-config'], cwd=tmp, env=env, capture_output=True).returncode:
        raise SystemExit('accepted unknown option')
print('Config schema, example and override checks passed')
