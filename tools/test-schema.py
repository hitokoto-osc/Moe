"""Check the typed example and generated schema without a Python YAML parser."""
import json
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
CRATE = ROOT / 'crates/moe-next'
BINARY = ROOT / 'target/debug' / ('moe.exe' if os.name == 'nt' else 'moe')
schema = json.loads(subprocess.check_output([BINARY, '--print-schema']))
if schema != json.loads((CRATE / 'config.schema.json').read_text(encoding='utf-8')):
    raise SystemExit('config.schema.json is stale')
openapi = json.loads(subprocess.check_output([BINARY, '--print-openapi']))
if openapi != json.loads((CRATE / 'admin.openapi.json').read_text(encoding='utf-8')):
    raise SystemExit('admin.openapi.json is stale')
admin_schemas = openapi['components']['schemas']
operation = openapi['paths']['/admin/api/v1/nodes/{id}/issue']['post']
days = admin_schemas['IssueRequest']['properties']['validity_days']
if (not openapi['openapi'].startswith('3.1.')
        or 'ca_issuer_enabled' not in admin_schemas['Session']['required']
        or set(admin_schemas['IssueRequest']['required']) != {'reason'}
        or (days['minimum'], days['maximum'], days['default']) != (1, 825, 365)
        or operation['operationId'] != 'issueNodeCertificate'
        or 'private_key_pem' not in admin_schemas['IssuedCertificate']['required']
        or 'issuer' in schema['properties']):
    raise SystemExit('node certificate issuance contract drift')
public_openapi = json.loads(subprocess.check_output([BINARY, '--print-public-openapi']))
assert openapi['info']['title'] == 'Moe Admin API'
assert public_openapi['info']['title'] == 'Moe Public API'
if public_openapi != json.loads((CRATE / 'public.openapi.json').read_text(encoding='utf-8')):
    raise SystemExit('public.openapi.json is stale')


def _matches_schema(doc, schema, value):
    if '$ref' in schema:
        name = schema['$ref'].rsplit('/', 1)[-1]
        return _matches_schema(doc, doc['components']['schemas'][name], value)
    if 'allOf' in schema:
        return all(_matches_schema(doc, sub, value) for sub in schema['allOf'])
    if 'oneOf' in schema:
        return sum(_matches_schema(doc, sub, value) for sub in schema['oneOf']) == 1
    types = schema.get('type')
    if isinstance(types, str):
        types = [types]
    if types is not None:
        ok_type = False
        for t in types:
            if t == 'null' and value is None:
                ok_type = True
            elif t == 'boolean' and isinstance(value, bool):
                ok_type = True
            elif t == 'integer' and isinstance(value, int) and not isinstance(value, bool):
                ok_type = True
            elif t == 'number' and isinstance(value, (int, float)) and not isinstance(value, bool):
                ok_type = True
            elif t == 'string' and isinstance(value, str):
                ok_type = True
            elif t == 'array' and isinstance(value, list):
                ok_type = True
            elif t == 'object' and isinstance(value, dict):
                ok_type = True
        if not ok_type:
            return False
    if 'enum' in schema and value not in schema['enum']:
        return False
    if isinstance(value, (int, float)) and not isinstance(value, bool):
        if 'minimum' in schema and value < schema['minimum']:
            return False
    if isinstance(value, list):
        if 'minItems' in schema and len(value) < schema['minItems']:
            return False
        if 'maxItems' in schema and len(value) > schema['maxItems']:
            return False
        if 'items' in schema:
            return all(_matches_schema(doc, schema['items'], item) for item in value)
    if isinstance(value, dict):
        if 'maxProperties' in schema and len(value) > schema['maxProperties']:
            return False
        for req in schema.get('required', []):
            if req not in value:
                return False
        props = schema.get('properties', {})
        addl = schema.get('additionalProperties', True)
        for k, v in value.items():
            if k in props:
                if not _matches_schema(doc, props[k], v):
                    return False
            elif addl is False:
                return False
            elif isinstance(addl, dict):
                if not _matches_schema(doc, addl, v):
                    return False
    return True


# Regression check for V1StatisticData / Envelope_V1StatisticData oneOf contract:
# recorded online/partial/down/miss fixtures must each match exactly one branch,
# arbitrary junk objects must fail, and wide u128 counter fields must not claim int64.
schemas = public_openapi['components']['schemas']
for field in ('total', 'past_minute', 'past_hour', 'past_day'):
    prop = schemas['Series']['properties'][field]
    if prop.get('type') != 'integer' or 'format' in prop or prop.get('minimum') != 0:
        raise SystemExit(f'Series.{field} must be unformatted non-negative integer')
for container, field, expected_len in (('Series', 'day_map', 24), ('All', 'five_minutes_map', 5)):
    arr = (
        schemas['All']['allOf'][1]['properties'][field]
        if container == 'All'
        else schemas[container]['properties'][field]
    )
    if arr.get('minItems') != expected_len or arr.get('maxItems') != expected_len:
        raise SystemExit(f'{container}.{field} must enforce exact length {expected_len}')
    if arr['items'].get('type') != 'integer' or 'format' in arr['items']:
        raise SystemExit(f'{container}.{field} items must be unformatted non-negative integer')

responses_fixture = json.loads(
    (ROOT / 'tests/fixtures/fc4e981/responses.json').read_text(encoding='utf-8')
)
env_ref = {'$ref': '#/components/schemas/Envelope_V1StatisticData'}
data_ref = {'$ref': '#/components/schemas/V1StatisticData'}
for case in ('online', 'partial', 'down', 'miss'):
    body = responses_fixture[case]['body']
    if not _matches_schema(public_openapi, env_ref, body):
        raise SystemExit(f'Envelope_V1StatisticData rejected valid {case} fixture')
if _matches_schema(public_openapi, data_ref, {'junk': 0}):
    raise SystemExit('V1StatisticData accepted arbitrary junk object')
junk_env = dict(responses_fixture['miss']['body'], data={'junk': 0})
if _matches_schema(public_openapi, env_ref, junk_env):
    raise SystemExit('Envelope_V1StatisticData accepted arbitrary junk data')
with tempfile.TemporaryDirectory() as tmp:
    file = Path(tmp) / 'config.yml'
    sample = (CRATE / 'config.example.yml').read_text(encoding='utf-8')
    file.write_text(sample, encoding='utf-8')
    env = {k: v for k, v in os.environ.items() if not k.startswith('MOE_')}
    subprocess.run([BINARY, '--check-config'], cwd=tmp, env=env, check=True)
    for bad in ['0', '65536', 'nope']:
        check = subprocess.run([BINARY, '--check-config'], cwd=tmp,
                               env=dict(env, MOE_PUBLIC__PORT=bad), capture_output=True)
        if not check.returncode:
            raise SystemExit('accepted invalid port')
    for bad in ['sqlite://', 'postgres://', 'mysql://invalid/registry']:
        check = subprocess.run([BINARY, '--check-config'], cwd=tmp,
                               env=dict(env, MOE_DATABASE=bad), capture_output=True)
        if not check.returncode:
            raise SystemExit('accepted invalid database URL')
    if not subprocess.run([BINARY, '--check-config'], cwd=tmp,
                          env=dict(env, MOE_INTERNAL__HOST='0.0.0.0'),
                          capture_output=True).returncode:
        raise SystemExit('accepted non-loopback internal host without opt-in')
    subprocess.run([BINARY, '--check-config'], cwd=tmp,
                   env=dict(env, MOE_INTERNAL__HOST='0.0.0.0',
                            MOE_INTERNAL__ALLOW_NON_LOOPBACK='true'),
                   check=True)
    if not subprocess.run([BINARY, '--check-config'], cwd=tmp,
                          env=dict(env, MOE_INTERNAL__HOST='8.8.8.8',
                                   MOE_INTERNAL__ALLOW_NON_LOOPBACK='true'),
                          capture_output=True).returncode:
        raise SystemExit('accepted public internal host even with opt-in')
    subprocess.run([BINARY, '--check-config'], cwd=tmp,
                   env=dict(env, MOE_TSDB__HOST='victoriametrics'),
                   check=True)
    for bad in ['8.8.8.8', '0.0.0.0', 'http://victoriametrics', 'user@vm', 'vm/path']:
        if not subprocess.run([BINARY, '--check-config'], cwd=tmp,
                              env=dict(env, MOE_TSDB__HOST=bad),
                              capture_output=True).returncode:
            raise SystemExit(f'accepted invalid tsdb host {bad}')
    file.write_text(sample + '\nunknown: true\n', encoding='utf-8')
    if not subprocess.run([BINARY, '--check-config'], cwd=tmp, env=env, capture_output=True).returncode:
        raise SystemExit('accepted unknown option')
print('Config schema, example and override checks passed')
