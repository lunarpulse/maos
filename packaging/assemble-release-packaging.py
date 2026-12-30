#!/usr/bin/env python3
"""Assemble the second signed denominator: packages AND verifier/recipe bytes.

Run as the runner user after native package builds. The caller signs and verifies
SHA256SUMS-packages with trusted locally built xtask, never this downloaded file.

The denominator holds both verifier scripts: `verify-release.py` (rendered into
recipes/) and the standalone evidence verifier, staged from its committed source
as `maos-verify-evidence.py`. The evidence verifier is a primary subject; when its
source is missing assembly fails and nothing is moved.
"""
import argparse
import hashlib
import json
import pathlib
import shutil
import tarfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
EVIDENCE_VERIFIER_SOURCE = ROOT / 'tools/verify-evidence/verify.py'
EVIDENCE_VERIFIER_NAME = 'maos-verify-evidence.py'
# Story 43.14: written into `dist` by packaging/okr-inputs.sh before assembly.
OKR_REPORT_NAME = 'maos-okr-report.json'
# Written into `dist` by `scripts/policy-toolchain.sh bundle-sources` before assembly.
SOLVER_SOURCES_NAME = 'maos-cvc5-sources.tar'


def assemble(directory, arches=('amd64', 'arm64'), verifier_source=EVIDENCE_VERIFIER_SOURCE):
    dist = pathlib.Path(directory)
    verifier_source = pathlib.Path(verifier_source)
    if not verifier_source.is_file():
        raise ValueError(
            f'the standalone evidence verifier is missing: {verifier_source} is the source of the '
            f'primary release subject {EVIDENCE_VERIFIER_NAME}; it ships from the evidence-core '
            'story and is never replaced by a stand-in')
    if not (dist / OKR_REPORT_NAME).is_file():
        raise ValueError(f'the crash and model report is missing: {dist / OKR_REPORT_NAME} is a primary release '
                         'subject; build it with packaging/okr-inputs.sh')
    if json.loads((dist / OKR_REPORT_NAME).read_bytes()).get('passed') is not True:
        raise ValueError(f'{OKR_REPORT_NAME} does not say passed: a failed report is never signed')
    if not (dist / SOLVER_SOURCES_NAME).is_file():
        raise ValueError(f'the solver sources are missing: the LGPL asks for them beside the cvc5 executable; write '
                         f'{dist / SOLVER_SOURCES_NAME} with scripts/policy-toolchain.sh bundle-sources')
    packages = sorted((dist / 'packages').glob('*.deb')) + sorted((dist / 'packages').glob('*.rpm'))
    if len(packages) != 2 * len(arches):
        raise ValueError(f'expected {len(arches)} deb and {len(arches)} RPM package(s): {packages}')
    for source in packages:
        source.replace(dist / source.name)
    recipes = ['maos.rb', 'PKGBUILD', 'maos.spec', 'verify-release.py']
    for name in recipes:
        shutil.copyfile(dist / 'recipes' / name, dist / name)
    shutil.copyfile(verifier_source, dist / EVIDENCE_VERIFIER_NAME)
    with tarfile.open(dist / 'debian-recipes.tar.gz', 'w:gz') as archive:
        archive.add(dist / 'recipes' / 'debian', arcname='debian')
    names = [source.name for source in packages] + recipes + [
        EVIDENCE_VERIFIER_NAME, OKR_REPORT_NAME, SOLVER_SOURCES_NAME, 'debian-recipes.tar.gz']
    lines = []
    for name in sorted(names):
        with (dist / name).open('rb') as artifact:
            lines.append(f'{hashlib.file_digest(artifact, "sha256").hexdigest()}  {name}\n')
    (dist / 'SHA256SUMS-packages').write_text(''.join(lines))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('directory')
    parser.add_argument('--arch', default='amd64,arm64',
                        help='comma-separated architectures built (one deb and one RPM each)')
    args = parser.parse_args()
    assemble(args.directory, tuple(a for a in args.arch.split(',') if a))
