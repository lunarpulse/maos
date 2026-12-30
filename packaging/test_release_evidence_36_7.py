#!/usr/bin/env python3
"""Story 36.7 negative and positive controls for release evidence.

No cargo, docker or network. The cargo derivations are replaced by SYNTHETIC
samples written by hand below: a `cargo metadata` resolve graph and a
`cargo tree --prefix none --format {p}` listing for a three-crate workspace. They
are not output of a real cargo run. The packages are real ar/tar `.deb` files built here; the `.rpm`
payload is a hand-built cpio archive read through a SYNTHETIC `rpm2cpio` stand-in
script (the real tool is not assumed). The standalone evidence verifier source
is a stand-in created inside a temporary tree.
"""
import contextlib
import hashlib
import importlib.util
import io
import json
import os
import pathlib
import re
import shutil
import stat
import sys
import tarfile
import tempfile
import unittest

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat

ROOT = pathlib.Path(__file__).resolve().parents[1]


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


verifier = load('verify_release_36_7', ROOT/'packaging/verify-release.py')
evidence = load('release_evidence_36_7', ROOT/'packaging/release-evidence.py')
assembly = load('assemble_36_7', ROOT/'packaging/assemble-release-packaging.py')

X86 = 'x86_64-unknown-linux-gnu'
ARM = 'aarch64-unknown-linux-gnu'
REGISTRY = 'registry+https://github.com/rust-lang/crates.io-index'
SERDE_SUM, CC_SUM, DERIVE_SUM = 'a' * 64, 'b' * 64, 'c' * 64
ENV = {
    'GITHUB_SHA': '1' * 40,
    'GITHUB_REPOSITORY': 'example/maos',
    'GITHUB_REF': 'refs/tags/v1.2.3',
    'GITHUB_WORKFLOW_REF': 'example/maos/.github/workflows/release.yml@refs/tags/v1.2.3',
    'GITHUB_RUN_ID': '7',
}
LOCK = f'''version = 4

[[package]]
name = "cc"
version = "1.0.0"
source = "{REGISTRY}"
checksum = "{CC_SUM}"

[[package]]
name = "maos-bin"
version = "1.0.0"

[[package]]
name = "maos-cli"
version = "1.0.0"

[[package]]
name = "serde"
version = "1.0.0"
source = "{REGISTRY}"
checksum = "{SERDE_SUM}"

[[package]]
name = "serde_derive"
version = "1.0.0"
source = "{REGISTRY}"
checksum = "{DERIVE_SUM}"
'''
WS = 'path+file:///w#'


def _pkg(name, source=None):
    prefix = WS if source is None else REGISTRY + '#'
    return {'id': f'{prefix}{name}@1.0.0', 'name': name, 'version': '1.0.0', 'source': source}


def _dep(name, kind=None):
    prefix = REGISTRY + '#' if name in ('serde', 'serde_derive', 'cc', 'trybuild') else WS
    return {'name': name, 'pkg': f'{prefix}{name}@1.0.0', 'dep_kinds': [{'kind': kind, 'target': None}]}


# SYNTHETIC `cargo metadata` sample: maos-bin -> serde (normal), cc (build), trybuild (dev);
# serde -> serde_derive; maos-cli -> serde.
METADATA = {
    'packages': [_pkg('maos-bin'), _pkg('maos-cli'), _pkg('serde', REGISTRY), _pkg('serde_derive', REGISTRY),
                 _pkg('cc', REGISTRY), _pkg('trybuild', REGISTRY)],
    'workspace_members': [WS + 'maos-bin@1.0.0', WS + 'maos-cli@1.0.0'],
    'resolve': {'nodes': [
        {'id': WS + 'maos-bin@1.0.0', 'deps': [_dep('serde'), _dep('cc', 'build'), _dep('trybuild', 'dev')]},
        {'id': WS + 'maos-cli@1.0.0', 'deps': [_dep('serde')]},
        {'id': REGISTRY + '#serde@1.0.0', 'deps': [_dep('serde_derive')]},
        {'id': REGISTRY + '#serde_derive@1.0.0', 'deps': []},
        {'id': REGISTRY + '#cc@1.0.0', 'deps': []},
        {'id': REGISTRY + '#trybuild@1.0.0', 'deps': []},
    ]},
}
# SYNTHETIC `cargo tree -e normal,build --prefix none --format {p}` samples.
TREES = {
    'maos-bin': 'maos-bin v1.0.0 (/w/crates/maos-bin)\nserde v1.0.0\nserde_derive v1.0.0 (proc-macro)\ncc v1.0.0\n',
    'maos-cli': 'maos-cli v1.0.0 (/w/crates/maos-cli)\nserde v1.0.0\nserde_derive v1.0.0 (proc-macro) (*)\n',
}


class FakeSource:
    def __init__(self, trees=None):
        self.trees = dict(TREES if trees is None else trees)

    def metadata(self, triple):
        return json.loads(json.dumps(METADATA))

    def tree(self, package, triple):
        return self.trees[package]


def sha(data):
    return hashlib.sha256(data).hexdigest()


def inventory_document():
    subjects = []
    for program, package in (('maos', 'maos-bin'), ('maosctl', 'maos-cli')):
        subjects.append({'step': 'binaries', 'class': 'binary', 'name': f'{program}-linux-amd64',
                         'cargo_package': package, 'target': X86})
    subjects += [
        {'step': 'packages', 'class': 'package', 'glob': '*.deb',
         'payload': {'linux-amd64': '*_amd64.deb', 'linux-arm64': '*_arm64.deb'}},
        {'step': 'packages', 'class': 'package', 'glob': '*.rpm',
         'payload': {'linux-amd64': '*.x86_64.rpm', 'linux-arm64': '*.aarch64.rpm'}},
        {'step': 'packages', 'class': 'script', 'name': 'verify-release.py', 'source': 'packaging/verify-release.py',
         'python_floor': '3.11', 'requires': ['python3 cryptography (Ed25519 signature check only)']},
        {'step': 'packages', 'class': 'script', 'name': 'maos-verify-evidence.py',
         'source': 'tools/verify-evidence/verify.py', 'python_floor': '3.9'},
    ]
    subjects += [{'step': 'packages', 'class': 'recipe', 'name': n}
                 for n in ('maos.rb', 'PKGBUILD', 'maos.spec', 'debian-recipes.tar.gz')]
    return {
        'schema': 'maos.release-subjects.v1',
        'steps': {'binaries': {'sums': 'SHA256SUMS'}, 'packages': {'sums': 'SHA256SUMS-packages'}},
        'targets': {X86: 'linux-amd64', ARM: 'linux-arm64'},
        'companions': {'sbom': '{subject}.cdx.json', 'provenance': '{release}.{step}.provenance.intoto.json'},
        'envelope': ['SHA256SUMS', 'SHA256SUMS.sig', 'SHA256SUMS-packages', 'SHA256SUMS-packages.sig'],
        'subjects': subjects,
    }


def ar_archive(members):
    out = b'!<arch>\n'
    for name, data in members:
        header = (name + '/').ljust(16) + '0'.ljust(12) + '0'.ljust(6) + '0'.ljust(6) + '100644'.ljust(8) \
            + str(len(data)).ljust(10) + '`\n'
        out += header.encode() + data + (b'\n' if len(data) % 2 else b'')
    return out


def tar_gz(files):
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode='w:gz') as archive:
        for name, data in files.items():
            info = tarfile.TarInfo(name)
            info.size = len(data)
            info.mode = 0o755
            archive.addfile(info, io.BytesIO(data))
    return buffer.getvalue()


def make_deb(files):
    return ar_archive([('debian-binary', b'2.0\n'), ('control.tar.gz', tar_gz({})),
                       ('data.tar.gz', tar_gz({'./usr/bin/' + n: d for n, d in files.items()}))])


def make_cpio(files):
    out = b''

    def entry(name, data, mode):
        nonlocal out
        encoded = name.encode() + b'\0'
        fields = [1, mode, 0, 0, 1, 0, len(data), 0, 0, 0, 0, len(encoded), 0]
        out += b'070701' + ''.join('%08X' % f for f in fields).encode() + encoded
        out += b'\0' * (-len(out) % 4) + data
        out += b'\0' * (-len(out) % 4)
    for name, data in files.items():
        entry('./usr/bin/' + name, data, 0o100755)
    entry('TRAILER!!!', b'', 0)
    return out


def assert_cyclonedx_shape(document):
    """The CycloneDX 1.5 required keys and the shapes the generator emits (no schema download)."""
    types = {'application', 'framework', 'library', 'container', 'platform', 'operating-system', 'device',
             'device-driver', 'firmware', 'file', 'machine-learning-model', 'data'}
    algorithms = {'MD5', 'SHA-1', 'SHA-256', 'SHA-384', 'SHA-512', 'SHA3-256', 'SHA3-384', 'SHA3-512',
                  'BLAKE2b-256', 'BLAKE2b-384', 'BLAKE2b-512', 'BLAKE3'}
    assert document.get('bomFormat') == 'CycloneDX' and document.get('specVersion') == '1.5', 'format'
    assert re.fullmatch(r'urn:uuid:[0-9a-f-]{36}', document.get('serialNumber', 'urn:uuid:' + '0' * 36)), 'serial'
    refs = set()

    def component(item):
        assert item.get('type') in types, f'component type missing: {item.get("name")}'
        assert isinstance(item.get('name'), str) and item['name'], 'component name'
        for hashed in item.get('hashes', []):
            assert hashed.get('alg') in algorithms and re.fullmatch(r'[0-9a-f]+', hashed.get('content', '')), 'hash'
        if 'bom-ref' in item:
            assert item['bom-ref'] not in refs, 'duplicate bom-ref'
            refs.add(item['bom-ref'])
    component(document['metadata']['component'])
    for item in document.get('components', []):
        component(item)
    for item in document.get('dependencies', []):
        assert item['ref'] in refs and all(r in refs for r in item.get('dependsOn', [])), 'dependency names an unknown ref'


class Fixture(unittest.TestCase):
    """A synthetic source tree and a fully generated, signed two-manifest release."""

    DEB = 'maos_1.2.3_amd64.deb'
    RPM = 'maos-1.2.3-1.x86_64.rpm'
    RELEASE = 'v1.2.3'

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        base = pathlib.Path(self.temp.name)
        self.root = base/'src'
        self.dist = base/'dist'
        (self.root/'packaging').mkdir(parents=True)
        (self.root/'tools/verify-evidence').mkdir(parents=True)
        self.dist.mkdir()
        (self.root/'Cargo.lock').write_text(LOCK)
        (self.root/'rust-toolchain.toml').write_text('[toolchain]\nchannel = "1.100.0"\n')
        shutil.copyfile(ROOT/'packaging/verify-release.py', self.root/'packaging/verify-release.py')
        (self.root/'tools/verify-evidence/verify.py').write_bytes(b'# synthetic stand-in for the evidence verifier\n')
        self.inventory_path = base/'inventory.json'
        self.write_inventory(inventory_document())
        self.key = Ed25519PrivateKey.from_private_bytes(bytes(range(32)))
        self.pubkey = self.key.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw).hex()
        # SYNTHETIC rpm2cpio: the stand-in `.rpm` files here already are cpio archives.
        self.tools = base/'tools-bin'
        self.tools.mkdir()
        fake = self.tools/'rpm2cpio'
        fake.write_text('#!/bin/sh\ncat "$1"\n')
        fake.chmod(0o755)
        saved = os.environ['PATH']
        os.environ['PATH'] = f'{self.tools}:{saved}'
        self.addCleanup(os.environ.__setitem__, 'PATH', saved)
        self.binaries = {'maos': b'binary bytes of maos', 'maosctl': b'binary bytes of maosctl'}

    def write_inventory(self, document):
        self.inventory_path.write_text(json.dumps(document))
        self.inv = evidence.load_inventory(self.inventory_path)

    def write_sums(self, name, files):
        lines = ''.join(f'{sha((self.dist/n).read_bytes())}  {n}\n' for n in sorted(files))
        (self.dist/name).write_text(lines)

    def stage_binaries(self):
        for program, data in self.binaries.items():
            (self.dist/f'{program}-linux-amd64').write_bytes(data)
        self.write_sums('SHA256SUMS', ['maos-linux-amd64', 'maosctl-linux-amd64'])

    def stage_packages(self, deb=None, rpm=None, deb_files=None, rpm_files=None):
        deb, rpm = deb or self.DEB, rpm or self.RPM
        (self.dist/deb).write_bytes(make_deb(deb_files if deb_files is not None else self.binaries))
        (self.dist/rpm).write_bytes(make_cpio(rpm_files if rpm_files is not None else self.binaries))
        for name in ('maos.rb', 'PKGBUILD', 'maos.spec', 'debian-recipes.tar.gz'):
            (self.dist/name).write_bytes(f'bytes of {name}'.encode())
        shutil.copyfile(self.root/'packaging/verify-release.py', self.dist/'verify-release.py')
        shutil.copyfile(self.root/'tools/verify-evidence/verify.py', self.dist/'maos-verify-evidence.py')
        self.package_names = [deb, rpm, 'maos.rb', 'PKGBUILD', 'maos.spec', 'debian-recipes.tar.gz',
                              'verify-release.py', 'maos-verify-evidence.py']
        self.write_sums('SHA256SUMS-packages', self.package_names)

    def generate(self, step, dist=None, source=None):
        return evidence.generate(self.inv, dist or self.dist, step, self.RELEASE, [X86], source or FakeSource(),
                                 self.root, ENV)

    def sign(self, dist=None):
        dist = dist or self.dist
        for name in ('SHA256SUMS', 'SHA256SUMS-packages'):
            if (dist/name).exists():
                manifest = (dist/name).read_bytes()
                (dist/(name + '.sig')).write_bytes(self.key.sign(hashlib.sha256(manifest).digest()))

    def build_release(self, **package_kwargs):
        self.stage_binaries()
        self.generate('binaries')
        self.stage_packages(**package_kwargs)
        self.generate('packages')
        self.sign()

    def verify(self, mode='require', names=(), **kwargs):
        with contextlib.redirect_stdout(io.StringIO()):
            return verifier.verify(self.dist, self.pubkey, list(names), evidence=mode, **kwargs)

    def relist(self, drop=(), only='SHA256SUMS'):
        """Rewrite a sums file from the bytes now on disk (minus `drop`) and sign again."""
        entries = verifier.parse_manifest((self.dist/only).read_bytes())
        self.write_sums(only, [n for n in entries if n not in drop])
        self.sign()

    @staticmethod
    def drop_component(document, predicate):
        gone = {c['bom-ref'] for c in document['components'] if predicate(c)}
        document['components'] = [c for c in document['components'] if c['bom-ref'] not in gone]
        document['dependencies'] = [
            dict(d, dependsOn=[r for r in d.get('dependsOn', []) if r not in gone])
            for d in document['dependencies'] if d['ref'] not in gone]

    def rebind(self, prov):
        """What a holder of the release key would do: make a statement agree with the files now on disk."""
        def change(document):
            for item in document['subject']:
                item['digest']['sha256'] = sha((self.dist/item['name']).read_bytes())
            run = document['predicate']['runDetails']
            run['byproducts'] = [{'name': b['name'], 'digest': {'sha256': sha((self.dist/b['name']).read_bytes())}}
                                 for b in run['byproducts'] if (self.dist/b['name']).exists()]
        self.edit_json(prov, change)

    def edit_json(self, name, change):
        path = self.dist/name
        document = json.loads(path.read_text())
        change(document)
        path.write_text(json.dumps(document, indent=2, sort_keys=True) + '\n')

    def refuses(self, pattern, call, *args, **kwargs):
        with self.assertRaisesRegex(ValueError, pattern):
            call(*args, **kwargs)


class Generation(Fixture):
    def test_release_with_evidence_verifies_offline_and_in_the_unsigned_rehearsal(self):
        self.build_release()
        self.assertEqual(self.verify('require'), 'verified')
        evidence.check(self.inv, self.dist, ['SHA256SUMS', 'SHA256SUMS-packages'], [X86], FakeSource(), self.root)

    def test_binary_sbom_is_the_normal_and_build_closure_with_lock_checksums(self):
        self.stage_binaries()
        self.generate('binaries')
        sbom = json.loads((self.dist/'maos-linux-amd64.cdx.json').read_text())
        self.assertEqual((sbom['bomFormat'], sbom['specVersion']), ('CycloneDX', '1.5'))
        self.assertEqual({c['name'] for c in sbom['components']}, {'maos-bin', 'serde', 'serde_derive', 'cc'})
        serde = next(c for c in sbom['components'] if c['name'] == 'serde')
        self.assertEqual(serde['hashes'], [{'alg': 'SHA-256', 'content': SERDE_SUM}])
        refs = {d['ref']: d['dependsOn'] for d in sbom['dependencies']}
        self.assertEqual(refs['pkg:cargo/serde@1.0.0'], ['pkg:cargo/serde_derive@1.0.0'])
        cli = json.loads((self.dist/'maosctl-linux-amd64.cdx.json').read_text())
        self.assertEqual({c['name'] for c in cli['components']}, {'maos-cli', 'serde', 'serde_derive'})

    def test_scripts_carry_their_own_python_floor_and_no_components(self):
        self.build_release()
        floors = {}
        for name in ('verify-release.py', 'maos-verify-evidence.py'):
            sbom = json.loads((self.dist/(name + '.cdx.json')).read_text())
            self.assertEqual(sbom['components'], [])
            props = {p['name']: p['value'] for p in sbom['metadata']['component']['properties']}
            floors[name] = props['maos:python-floor']
        self.assertEqual(floors, {'verify-release.py': '3.11', 'maos-verify-evidence.py': '3.9'})
        self.assertFalse((self.dist/'maos.rb.cdx.json').exists())
        listed = verifier.parse_manifest((self.dist/'SHA256SUMS-packages').read_bytes())
        self.assertNotIn('maos.rb.cdx.json', listed)
        self.assertIn('maos.rb', listed)

    def test_package_sbom_names_payload_binaries_by_digest_and_their_sbom_digests(self):
        self.build_release()
        sbom = json.loads((self.dist/f'{self.DEB}.cdx.json').read_text())
        by_name = {c['name']: c for c in sbom['components']}
        self.assertEqual(set(by_name), {'maos-linux-amd64', 'maosctl-linux-amd64'})
        for name, component in by_name.items():
            self.assertEqual(component['hashes'][0]['content'], sha((self.dist/name).read_bytes()))
            prop = {p['name']: p['value'] for p in component['properties']}
            self.assertEqual(prop['maos:sbom-sha256'], sha((self.dist/(name + '.cdx.json')).read_bytes()))

    def test_provenance_is_in_toto_v1_slsa_v1_with_revision_builder_inputs_byproducts_and_no_finish_time(self):
        self.build_release()
        statement = json.loads((self.dist/'v1.2.3.binaries.provenance.intoto.json').read_text())
        self.assertEqual(statement['_type'], 'https://in-toto.io/Statement/v1')
        self.assertEqual(statement['predicateType'], 'https://slsa.dev/provenance/v1')
        definition = statement['predicate']['buildDefinition']
        self.assertEqual(definition['internalParameters']['buildLevelClaim'], 'SLSA_BUILD_LEVEL_1')
        inputs = {i['name']: i for i in definition['resolvedDependencies']}
        self.assertEqual(inputs['source']['digest']['gitCommit'], '1' * 40)
        self.assertEqual(inputs['Cargo.lock']['digest']['sha256'], sha(LOCK.encode()))
        run = statement['predicate']['runDetails']
        self.assertEqual(run['builder']['id'],
                         'https://github.com/example/maos/.github/workflows/release.yml@refs/tags/v1.2.3')
        self.assertNotIn('finishedOn', run.get('metadata', {}))
        listed = verifier.parse_manifest((self.dist/'SHA256SUMS').read_bytes())
        self.assertEqual({b['name']: b['digest']['sha256'] for b in run['byproducts']},
                         {n: h for n, h in listed.items() if n.endswith('.cdx.json')})

    def test_same_inputs_give_the_same_bytes(self):
        self.build_release()
        other = pathlib.Path(self.temp.name)/'dist2'
        other.mkdir()
        for path in self.dist.iterdir():
            if verifier.companion_kind(path.name) is None and not path.name.endswith('.sig'):
                shutil.copyfile(path, other/path.name)
        for name, files in (('SHA256SUMS', ['maos-linux-amd64', 'maosctl-linux-amd64']),
                            ('SHA256SUMS-packages', self.package_names)):
            (other/name).write_text(''.join(f'{sha((other/n).read_bytes())}  {n}\n' for n in sorted(files)))
        for step in ('binaries', 'packages'):
            self.generate(step, dist=other)
        for path in sorted(self.dist.iterdir()):
            if verifier.companion_kind(path.name):
                self.assertEqual(path.read_bytes(), (other/path.name).read_bytes(), path.name)

    def test_a_tilde_release_name_signs_and_verifies_also_under_githubs_dot_renaming(self):
        self.RELEASE = 'v1.2.3-rc.2'
        deb, rpm = 'maos_1.2.3~rc.2_amd64.deb', 'maos-1.2.3~rc.2-1.x86_64.rpm'
        self.stage_binaries()
        self.generate('binaries')
        self.stage_packages(deb=deb, rpm=rpm)
        self.generate('packages')
        self.sign()
        self.assertEqual(self.verify('require'), 'verified')
        for name in (deb, rpm, deb + '.cdx.json', rpm + '.cdx.json'):
            (self.dist/name).rename(self.dist/name.replace('~', '.'))
        self.assertEqual(self.verify('require'), 'verified')


class Aliases(Fixture):
    def test_an_unsigned_dot_name_beside_the_authentic_tilde_name_is_refused(self):
        self.RELEASE = 'v1.2.3-rc.2'
        deb = 'maos_1.2.3~rc.2_amd64.deb'
        self.stage_binaries()
        self.generate('binaries')
        self.stage_packages(deb=deb)
        self.generate('packages')
        self.sign()
        (self.dist/deb.replace('~', '.')).write_bytes(b'unsigned sibling')
        self.refuses('primary asset not listed.*maos_1.2.3.rc.2_amd64.deb', self.verify)


class Refusals(Fixture):
    def test_empty_inventory_fails(self):
        document = inventory_document()
        document['subjects'] = []
        self.inventory_path.write_text(json.dumps(document))
        self.refuses('inventory is empty', evidence.load_inventory, self.inventory_path)

    def test_inventory_with_no_subject_for_the_requested_targets_fails(self):
        self.stage_binaries()
        self.refuses('no primary subject resolves', evidence.generate, self.inv, self.dist, 'binaries',
                     'v1', [ARM], FakeSource(), self.root, ENV)

    def test_unclassified_inventory_subject_fails(self):
        document = inventory_document()
        document['subjects'][0]['class'] = 'container'
        self.inventory_path.write_text(json.dumps(document))
        self.refuses('unclassified subject', evidence.load_inventory, self.inventory_path)

    def test_unclassified_subject_in_the_sums_file_fails(self):
        self.stage_binaries()
        (self.dist/'stray-tool').write_bytes(b'not in the inventory')
        self.write_sums('SHA256SUMS', ['maos-linux-amd64', 'maosctl-linux-amd64', 'stray-tool'])
        self.refuses('unclassified subject.*stray-tool', self.generate, 'binaries')

    def test_unclassified_published_file_fails_the_preflight_even_after_a_blank_line(self):
        text = 'x:\n  files: |\n    dist/maos-linux-amd64\n\n    dist/surprise.bin\n'
        self.refuses('unclassified subject.*surprise.bin', evidence.preflight, self.inv, self.root, text)

    def test_primary_subject_missing_from_the_sums_file_fails(self):
        self.stage_binaries()
        self.write_sums('SHA256SUMS', ['maos-linux-amd64'])
        self.refuses('not listed in SHA256SUMS.*maosctl', self.generate, 'binaries')

    def test_missing_standalone_verifier_fails_by_name_and_nothing_stands_in(self):
        (self.root/'tools/verify-evidence/verify.py').unlink()
        self.refuses('maos-verify-evidence.py.*verify.py is missing', evidence.preflight, self.inv, self.root)
        (self.dist/'packages').mkdir()
        for name in ('a_amd64.deb', 'b_arm64.deb', 'a.x86_64.rpm', 'b.aarch64.rpm'):
            (self.dist/'packages'/name).write_bytes(b'x')
        self.refuses('standalone evidence verifier is missing', assembly.assemble, self.dist,
                     verifier_source=self.root/'tools/verify-evidence/verify.py')
        self.assertEqual(len(list((self.dist/'packages').iterdir())), 4, 'assembly moved packages before failing')

    def test_missing_sbom_fails_the_verifier(self):
        self.build_release()
        (self.dist/'maos-linux-amd64.cdx.json').unlink()
        self.rebind('v1.2.3.binaries.provenance.intoto.json')
        self.relist(drop=['maos-linux-amd64.cdx.json'])
        self.refuses('subject without SBOM: maos-linux-amd64|no byproduct digest for the SBOM', self.verify)

    def test_missing_provenance_fails_the_verifier(self):
        self.build_release()
        (self.dist/'v1.2.3.binaries.provenance.intoto.json').unlink()
        self.relist(drop=['v1.2.3.binaries.provenance.intoto.json'])
        self.refuses('subject without provenance', self.verify)

    def test_a_crate_the_sbom_lacks_fails_the_check_and_a_surplus_crate_is_allowed(self):
        self.stage_binaries()
        self.generate('binaries')
        self.sign()
        original = (self.dist/'maos-linux-amd64.cdx.json').read_text()
        self.edit_json('maos-linux-amd64.cdx.json',
                       lambda d: self.drop_component(d, lambda c: c['name'] == 'serde_derive'))
        self.rebind('v1.2.3.binaries.provenance.intoto.json')
        self.relist()
        args = (self.inv, self.dist, ['SHA256SUMS'], [X86], FakeSource(), self.root)
        self.refuses('SBOM lacks crate.*serde_derive 1.0.0', evidence.check, *args)
        (self.dist/'maos-linux-amd64.cdx.json').write_text(original)
        self.edit_json('maos-linux-amd64.cdx.json', lambda d: d['components'].append(
            {'type': 'library', 'bom-ref': 'pkg:cargo/cc-extra@9.0.0', 'name': 'cc-extra', 'version': '9.0.0'}))
        self.rebind('v1.2.3.binaries.provenance.intoto.json')
        self.relist()
        evidence.check(*args)

    def test_changed_binary_sbom_no_longer_matches_the_package_that_names_its_digest(self):
        self.build_release()
        self.edit_json('maos-linux-amd64.cdx.json', lambda d: self.drop_component(d, lambda c: c['name'] == 'serde_derive'))
        self.rebind('v1.2.3.binaries.provenance.intoto.json')
        self.relist()
        self.refuses('names a different SBOM digest', self.verify)

    def test_a_crate_cargo_tree_finds_and_metadata_lacks_fails_generation(self):
        self.stage_binaries()
        trees = dict(TREES, **{'maos-bin': TREES['maos-bin'] + 'extra-crate v2.0.0\n'})
        self.refuses('SBOM lacks crate.*extra-crate 2.0.0', self.generate, 'binaries', source=FakeSource(trees))

    def test_a_crate_absent_from_cargo_lock_fails_generation(self):
        self.stage_binaries()
        (self.root/'Cargo.lock').write_text(LOCK.replace('name = "cc"', 'name = "cc-renamed"'))
        self.refuses('cc 1.0.0 in cargo metadata is not in Cargo.lock', self.generate, 'binaries')

    def test_sbom_naming_another_digest_fails(self):
        self.build_release()
        self.edit_json('maos-linux-amd64.cdx.json',
                       lambda d: d['metadata']['component']['hashes'][0].update(content='0' * 64))
        self.rebind('v1.2.3.binaries.provenance.intoto.json')
        self.relist()
        self.refuses('digest mismatch for subject maos-linux-amd64', self.verify)

    def test_provenance_naming_another_digest_fails(self):
        self.build_release()
        self.edit_json('v1.2.3.binaries.provenance.intoto.json',
                       lambda d: d['subject'][0]['digest'].update(sha256='0' * 64))
        self.relist()
        self.refuses('digest mismatch for subject', self.verify)

    def test_a_stale_byproduct_digest_fails(self):
        self.build_release()
        self.edit_json('v1.2.3.binaries.provenance.intoto.json',
                       lambda d: d['predicate']['runDetails']['byproducts'][0]['digest'].update(sha256='0' * 64))
        self.relist()
        self.refuses('digest mismatch for byproduct', self.verify)

    def test_changed_companion_bytes_fail_the_signed_digest(self):
        self.build_release()
        path = self.dist/'maos-linux-amd64.cdx.json'
        path.write_bytes(path.read_bytes() + b' ')
        self.refuses('SHA256 mismatch: maos-linux-amd64.cdx.json', self.verify)

    def test_a_companion_beside_the_release_but_not_listed_fails(self):
        self.build_release()
        shutil.copyfile(self.dist/'maosctl-linux-amd64.cdx.json', self.dist/'extra.cdx.json')
        self.refuses('companion not listed.*extra.cdx.json', self.verify)

    def test_an_unlisted_primary_asset_fails_a_full_release(self):
        self.build_release()
        (self.dist/'maos-extra-linux-amd64').write_bytes(b'not signed')
        self.refuses('primary asset not listed.*maos-extra-linux-amd64', self.verify)

    def test_sbom_listed_in_the_other_manifest_than_its_subject_fails(self):
        self.build_release()
        packages = verifier.parse_manifest((self.dist/'SHA256SUMS-packages').read_bytes())
        self.write_sums('SHA256SUMS-packages', list(packages) + ['maos-linux-amd64.cdx.json'])
        entries = verifier.parse_manifest((self.dist/'SHA256SUMS').read_bytes())
        self.write_sums('SHA256SUMS', [n for n in entries if n != 'maos-linux-amd64.cdx.json'])
        self.sign()
        self.refuses('subject without SBOM: maos-linux-amd64|SBOM names no subject|not an SBOM its manifest lists', self.verify)

    def test_script_sbom_with_a_component_fails(self):
        self.build_release()
        self.edit_json('verify-release.py.cdx.json',
                       lambda d: d.update(components=[{'type': 'library', 'name': 'left-pad', 'version': '1'}]))
        self.rebind('v1.2.3.packages.provenance.intoto.json')
        self.relist(only='SHA256SUMS-packages')
        self.refuses('zero third-party components', self.verify)

    def test_an_sbom_floor_that_differs_from_the_inventory_fails_the_check(self):
        self.build_release()

        def change(document):
            for prop in document['metadata']['component']['properties']:
                if prop['name'] == 'maos:python-floor':
                    prop['value'] = '3.11'
        self.edit_json('maos-verify-evidence.py.cdx.json', change)
        self.rebind('v1.2.3.packages.provenance.intoto.json')
        self.relist(only='SHA256SUMS-packages')
        self.refuses('Python floor', evidence.check, self.inv, self.dist, ['SHA256SUMS', 'SHA256SUMS-packages'],
                     [X86], FakeSource(), self.root)

    def test_package_payload_digest_that_differs_from_the_binary_fails(self):
        self.build_release()

        def change(document):
            document['components'][0]['hashes'][0]['content'] = '0' * 64
        self.edit_json(f'{self.DEB}.cdx.json', change)
        self.rebind('v1.2.3.packages.provenance.intoto.json')
        self.relist(only='SHA256SUMS-packages')
        self.refuses('digest mismatch for payload', self.verify)

    def test_a_claim_above_build_l1_fails(self):
        self.build_release()
        self.edit_json('v1.2.3.binaries.provenance.intoto.json',
                       lambda d: d['predicate']['buildDefinition']['internalParameters'].update(buildLevelClaim='SLSA_BUILD_LEVEL_2'))
        self.relist()
        self.refuses('claims only SLSA_BUILD_LEVEL_1', self.verify)

    def test_every_generated_sbom_has_the_cyclonedx_15_required_shape(self):
        self.build_release()
        for path in sorted(self.dist.glob('*.cdx.json')):
            assert_cyclonedx_shape(json.loads(path.read_text()))
        broken = json.loads((self.dist/'maos-linux-amd64.cdx.json').read_text())
        broken['components'][0].pop('type')
        with self.assertRaisesRegex(AssertionError, 'type'):
            assert_cyclonedx_shape(broken)
        broken = json.loads((self.dist/'maos-linux-amd64.cdx.json').read_text())
        broken['dependencies'].append({'ref': 'pkg:cargo/ghost@1.0.0'})
        with self.assertRaisesRegex(AssertionError, 'unknown ref'):
            assert_cyclonedx_shape(broken)

    def test_generation_refuses_a_subject_whose_bytes_differ_from_the_sums_file(self):
        self.stage_binaries()
        (self.dist/'maos-linux-amd64').write_bytes(b'changed after the sums file was written')
        self.refuses('maos-linux-amd64: digest differs from SHA256SUMS', self.generate, 'binaries')

    def test_a_staged_script_that_differs_from_its_source_fails_generation(self):
        self.stage_binaries()
        self.generate('binaries')
        self.stage_packages()
        (self.dist/'maos-verify-evidence.py').write_bytes(b'# another file')
        self.write_sums('SHA256SUMS-packages', self.package_names)
        self.refuses('differs from tools/verify-evidence/verify.py', self.generate, 'packages')

    def test_two_packages_for_one_architecture_fail(self):
        self.stage_binaries()
        self.generate('binaries')
        self.stage_packages()
        (self.dist/'other_amd64.deb').write_bytes(b'x')
        self.refuses('expected exactly one \\*.deb package', self.generate, 'packages')


class PackagePayloads(Fixture):
    def test_a_deb_that_installs_a_different_binary_than_the_inventory_fails_generation(self):
        self.stage_binaries()
        self.generate('binaries')
        self.stage_packages(deb_files={'maos': b'something else', 'maosctl': self.binaries['maosctl']})
        self.refuses('installed binaries differ from the signed inventory.*maos', self.generate, 'packages')

    def test_a_deb_that_lacks_an_inventory_binary_fails_generation(self):
        self.stage_binaries()
        self.generate('binaries')
        self.stage_packages(deb_files={'maos': self.binaries['maos']})
        self.refuses('installed binaries differ', self.generate, 'packages')

    def test_a_rpm_payload_is_compared_too(self):
        self.stage_binaries()
        self.generate('binaries')
        self.stage_packages(rpm_files={'maos': self.binaries['maos'], 'maosctl': b'tampered'})
        self.refuses('installed binaries differ.*maosctl', self.generate, 'packages')

    def test_reading_an_rpm_without_rpm2cpio_fails_closed(self):
        self.stage_binaries()
        self.generate('binaries')
        self.stage_packages()
        (self.tools/'rpm2cpio').unlink()
        saved = os.environ['PATH']
        os.environ['PATH'] = str(self.tools)
        try:
            self.refuses('needs rpm2cpio', self.generate, 'packages')
        finally:
            os.environ['PATH'] = saved

    def test_a_zstd_deb_without_a_zstd_tool_fails_closed(self):
        (self.dist/'z_amd64.deb').write_bytes(ar_archive([('debian-binary', b'2.0\n'), ('data.tar.zst', b'x')]))
        saved = os.environ['PATH']
        os.environ['PATH'] = str(self.tools)
        try:
            self.refuses('no zstd tool', evidence.installed_binaries, self.dist, 'z_amd64.deb')
        finally:
            os.environ['PATH'] = saved


class FullReleaseAndFiles(Fixture):
    def test_require_evidence_wants_both_envelopes(self):
        self.stage_binaries()
        self.generate('binaries')
        self.sign()
        self.refuses('full release', self.verify, 'require', sums=('SHA256SUMS',))
        self.refuses('a full release needs its manifest.*SHA256SUMS-packages', self.verify, 'require')

    def test_require_evidence_on_a_partly_downloaded_legacy_release_says_none_first(self):
        self.stage_binaries()
        self.sign()
        (self.dist/'maosctl-linux-amd64').unlink()
        out = io.StringIO()
        with contextlib.redirect_stdout(out), self.assertRaisesRegex(ValueError, 'evidence required'):
            verifier.verify(self.dist, self.pubkey, [], evidence='require')
        self.assertIn('evidence: none', out.getvalue())

    def test_a_manifest_name_that_escapes_the_directory_or_repeats_fails(self):
        self.stage_binaries()
        self.sign()
        self.refuses('not a manifest name', self.verify, None, ['maos-linux-amd64'], sums=('../SHA256SUMS',))
        self.refuses('named twice', self.verify, None, ['maos-linux-amd64'], sums=('SHA256SUMS', 'SHA256SUMS'))

    def test_a_symlinked_or_fifo_envelope_is_refused_not_followed_or_blocked_on(self):
        self.stage_binaries()
        self.sign()
        sig = self.dist/'SHA256SUMS.sig'
        real = self.dist/'elsewhere.sig'
        sig.rename(real)
        sig.symlink_to(real)
        self.refuses('not a regular artifact: SHA256SUMS.sig', self.verify, None, ['maos-linux-amd64'], sums=('SHA256SUMS',))
        sig.unlink()
        os.mkfifo(sig)
        self.refuses('not a regular artifact: SHA256SUMS.sig', self.verify, None, ['maos-linux-amd64'], sums=('SHA256SUMS',))

    def test_a_companion_is_parsed_from_the_bytes_that_were_hashed(self):
        self.build_release()
        calls = []
        original = verifier.read_checked

        def recording(directory, name, expected):
            data = original(directory, name, expected)
            calls.append(name)
            return data
        verifier.read_checked = recording
        try:
            self.verify('require')
        finally:
            verifier.read_checked = original
        companions = [n for n in verifier.parse_manifest((self.dist/'SHA256SUMS').read_bytes())
                      if verifier.companion_kind(n)]
        for name in companions:
            self.assertEqual(calls.count(name), 1, name)


class NoEvidence(Fixture):
    def test_a_release_without_evidence_prints_none_and_passes_by_default(self):
        self.stage_binaries()
        self.sign()
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            state = verifier.verify(self.dist, self.pubkey, ['maos-linux-amd64'])
        self.assertEqual(state, 'none')
        self.assertIn('evidence: none', out.getvalue())

    def test_require_evidence_fails_for_a_release_without_evidence(self):
        self.stage_binaries()
        self.sign()
        out = io.StringIO()
        with contextlib.redirect_stdout(out), self.assertRaisesRegex(ValueError, 'evidence required'):
            verifier.verify(self.dist, self.pubkey, [], evidence='require')
        self.assertIn('evidence: none', out.getvalue(), 'a legacy release with one envelope still says so')

    def test_command_line_require_evidence_exits_one_and_default_exits_zero(self):
        self.stage_binaries()
        self.sign()
        base = ['--directory', str(self.dist), '--pubkey', self.pubkey]
        for args, status in ((base + ['maos-linux-amd64'], 0), (base + ['--require-evidence'], 1)):
            with self.subTest(args=args), contextlib.redirect_stdout(io.StringIO()), \
                    contextlib.redirect_stderr(io.StringIO()):
                saved = sys.argv
                sys.argv = ['verify-release.py'] + args
                try:
                    self.assertEqual(verifier.main(), status)
                finally:
                    sys.argv = saved

    def test_evidence_that_is_listed_but_not_asked_for_is_reported_not_checked(self):
        self.build_release()
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            state = verifier.verify(self.dist, self.pubkey, ['maos-linux-amd64'], sums=('SHA256SUMS',))
        self.assertEqual(state, 'unchecked')
        self.assertIn('not checked', out.getvalue())

    def test_forged_signature_still_fails_before_any_evidence_is_read(self):
        self.build_release()
        zero = Ed25519PrivateKey.from_private_bytes(bytes(32))
        (self.dist/'SHA256SUMS.sig').write_bytes(zero.sign(hashlib.sha256((self.dist/'SHA256SUMS').read_bytes()).digest()))
        with self.assertRaises(Exception):
            self.verify()


class VendoredSolver(unittest.TestCase):
    """Story 43.14: the solver is never built here, so its SBOM is written from the pinned upstream archive."""

    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = pathlib.Path(self.directory.name)
        self.bytes = b'the pinned solver'
        pins = self.root/evidence.SOLVER_PINS
        pins.parent.mkdir(parents=True)
        pins.write_text(json.dumps({'cvc5': {'version': '1.3.1', 'platforms': {'linux-x86_64': {
            'url': 'https://example.invalid/cvc5-Linux-x86_64-static.zip', 'archive_sha256': 'a'*64,
            'executable_sha256': hashlib.sha256(self.bytes).hexdigest()}}}}))
        self.subject = {
            'step': 'binaries', 'class': 'binary', 'name': 'maos-cvc5-linux-amd64', 'target': X86,
            'vendored': {'name': 'cvc5', 'version': '1.3.1', 'platform': 'linux-x86_64', 'sha256': 'a'*64,
                         'url': 'https://example.invalid/cvc5-Linux-x86_64-static.zip', 'licence': 'BSD-3-Clause'},
        }

    def sbom(self, subject, data):
        return evidence.vendored_sbom(subject, hashlib.sha256(data).hexdigest(), self.root)

    def test_the_sbom_names_the_upstream_archive_and_its_licence(self):
        component, = self.sbom(self.subject, self.bytes)['components']
        self.assertEqual((component['name'], component['version']), ('cvc5', '1.3.1'))
        self.assertEqual(component['hashes'][0]['content'], 'a'*64)
        self.assertEqual(component['licenses'][0]['license']['name'], 'BSD-3-Clause')

    def test_a_file_that_is_not_the_pinned_executable_is_refused(self):
        with self.assertRaisesRegex(ValueError, 'not the pinned executable'):
            self.sbom(self.subject, b'another solver')

    def test_an_inventory_that_names_another_archive_is_refused(self):
        for key, value in (('sha256', 'b'*64), ('version', '1.3.0'), ('url', 'https://example.invalid/x-gpl.zip')):
            subject = {**self.subject, 'vendored': {**self.subject['vendored'], key: value}}
            with self.assertRaisesRegex(ValueError, 'differs from'):
                self.sbom(subject, self.bytes)


class CommittedInventory(unittest.TestCase):
    """The committed inventory against the workflow and the xtask denominator."""

    def setUp(self):
        self.inv = evidence.load_inventory(ROOT/'packaging/release-subjects.json')
        self.workflow = (ROOT/'.github/workflows/release.yml').read_text(encoding='utf-8')

    def test_every_published_file_is_classified_and_every_subject_is_published(self):
        with tempfile.TemporaryDirectory() as temp:
            stub = pathlib.Path(temp)
            for subject in self.inv.subjects:
                if subject['class'] == 'script':
                    path = stub/subject['source']
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_bytes(b'# synthetic source for the classification test\n')
            evidence.preflight(self.inv, stub, self.workflow)

    def test_binary_subjects_are_exactly_the_xtask_artifacts_times_the_release_targets(self):
        source = (ROOT/'xtask/src/release_dry_run.rs').read_text(encoding='utf-8')
        artifacts = re.findall(r'package: "([^"]+)",\s*binary: "([^"]+)"', source)
        self.assertEqual(len(artifacts), 6)
        solver = re.search(r'pub const SOLVER: &str = "([^"]+)";', source)[1]
        expected = {f'{binary}-{suffix}': package
                    for suffix in self.inv.targets.values() for package, binary in artifacts}
        expected.update({f'{solver}-{suffix}': None for suffix in self.inv.targets.values()})
        actual = {s['name']: s.get('cargo_package') for s in self.inv.subjects if s['class'] == 'binary'}
        self.assertEqual(actual, expected)

    def test_inventory_classifies_both_verifier_scripts_with_their_floors_and_the_four_recipes(self):
        by_class = {}
        for subject in self.inv.subjects:
            by_class.setdefault(subject['class'], []).append(subject.get('name') or subject['glob'])
        self.assertEqual(sorted(by_class['script']), ['maos-verify-evidence.py', 'verify-release.py'])
        self.assertEqual(sorted(by_class['recipe']),
                         ['PKGBUILD', 'debian-recipes.tar.gz', 'maos-cvc5-sources.tar', 'maos-okr-report.json',
                          'maos.rb', 'maos.spec'])
        self.assertEqual(sorted(by_class['package']), ['*.deb', '*.rpm'])
        self.assertEqual(len(by_class['binary']), 21)
        floors = {s['name']: s['python_floor'] for s in self.inv.subjects if s['class'] == 'script'}
        self.assertEqual(floors, {'verify-release.py': '3.11', 'maos-verify-evidence.py': '3.9'})

    def test_the_assembly_stages_exactly_the_inventory_package_step_subjects(self):
        text = (ROOT/'packaging/assemble-release-packaging.py').read_text(encoding='utf-8')
        for subject in self.inv.subjects:
            if subject['step'] == 'packages' and subject['class'] in ('script', 'recipe'):
                self.assertIn(subject['name'], text)


if __name__ == '__main__':
    unittest.main()
