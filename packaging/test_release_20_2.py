#!/usr/bin/env python3
"""Real signatures and adversarial exact-name/trace vectors; no cargo subprocess."""
import ast
import hashlib
import importlib.util
import os
import pathlib
import tempfile
import shutil
import shlex
import re
import subprocess
import sys
import unittest

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat

ROOT = pathlib.Path(__file__).resolve().parents[1]


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


verifier = load('verifier', ROOT/'packaging/verify-release.py')
trace = load('trace', ROOT/'tests/air-gap-trace.py')
assembly = load('assembly', ROOT/'packaging/assemble-release-packaging.py')
release_run = load('release_run', ROOT/'packaging/release-run.py')
forger = load('forger', ROOT/'packaging/forge-recipe-signature.py')


def aur_recipe():
    """The PKGBUILD as rendered, without its architecture source block."""
    licence = (ROOT/'packaging/licenses/cvc5-COPYING').read_text(encoding='utf-8')
    text = (ROOT/'packaging/aur/PKGBUILD').read_text()
    return text.replace('@ARCH_SOURCES@', '').replace('@CVC5_COPYING@', licence)


class ReleaseControls(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.dist = pathlib.Path(self.temp.name)
        self.key = Ed25519PrivateKey.from_private_bytes(bytes(range(32)))
        self.pubkey = self.key.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw).hex()
        (self.dist/'maos-linux-amd64').write_bytes(b'actual signed artifact bytes')
        digest = hashlib.sha256((self.dist/'maos-linux-amd64').read_bytes()).hexdigest()
        self.manifest = f'{digest}  maos-linux-amd64\n'.encode()
        self.sign(self.manifest)

    def sign(self, manifest):
        (self.dist/'SHA256SUMS').write_bytes(manifest)
        (self.dist/'SHA256SUMS.sig').write_bytes(self.key.sign(hashlib.sha256(manifest).digest()))

    def verify(self):
        verifier.verify(self.dist, self.pubkey, ['maos-linux-amd64'])

    def test_ac1_ac2_signed_bytes_pass(self):
        self.verify()

    def test_ac1_forged_signature_refused(self):
        zero = Ed25519PrivateKey.from_private_bytes(bytes(32))
        (self.dist/'SHA256SUMS.sig').write_bytes(zero.sign(hashlib.sha256(self.manifest).digest()))
        with self.assertRaises(Exception):
            self.verify()

    def test_ac5_changed_byte_refused(self):
        (self.dist/'maos-linux-amd64').write_bytes(b'tampered signed artifact bytes')
        with self.assertRaisesRegex(ValueError, 'SHA256 mismatch'):
            self.verify()

    def test_ac1_exact_filename_not_regex_substring(self):
        self.sign(self.manifest.replace(b'maos-linux-amd64', b'prefix-maos-linux-amd64'))
        with self.assertRaisesRegex(ValueError, 'missing exact'):
            self.verify()

    def test_ac2_duplicate_manifest_entry_refused(self):
        self.sign(self.manifest+self.manifest)
        with self.assertRaisesRegex(ValueError, 'duplicate'):
            self.verify()

    def test_ac3_outbound_canary_and_unix_exclusion(self):
        text = '\n'.join([
            '10 socket(AF_INET, SOCK_STREAM, IPPROTO_TCP) = 3',
            '10 connect(3<TCP:[1]>, {sa_family=AF_INET, sin_port=htons(443)}, 16) = -1 ENETUNREACH',
            '11 connect(4<UNIX-STREAM:[2]>, {sa_family=AF_UNIX, sun_path="/tmp/maos"}, 16) = 0',
            '12 sendmsg(5<UDPv6:[3]>, {msg_name=NULL}, 0) = 8',
        ])
        inet, other = trace.outbound(text)
        self.assertEqual(len(inet), 2)
        self.assertEqual(other, {'AF_UNIX': 1})
        self.assertEqual(trace.outbound('socket(AF_INET, SOCK_STREAM, 0) = 3')[0], [])

    def test_review_f6_sendmmsg_cannot_hide_an_outbound_attempt(self):
        inet, _ = trace.outbound('12 sendmmsg(5<UDPv6:[3]>, [{msg_hdr={msg_name=NULL}}], 1, 0) = 1')
        self.assertEqual(len(inet), 1)

    def test_review_f6_io_uring_is_uninspectable_not_a_clean_witness(self):
        _, other = trace.outbound('12 io_uring_enter(7<anon_inode:[io_uring]>, 1, 1, 0, NULL, 8) = 1')
        self.assertEqual(other.get('io_uring_enter'), 1)

    def test_review_f1_packaging_manifest_covers_executable_verifier_and_every_recipe(self):
        packages = self.dist/'packages'
        packages.mkdir()
        for name in ['amd64.deb', 'arm64.deb', 'amd64.rpm', 'arm64.rpm']:
            (packages/name).write_bytes(b'opaque manifest-unit-test package fixture')
        recipes = self.dist/'recipes'
        shutil.copytree(ROOT/'packaging/deb', recipes/'debian')
        for source, target in [('homebrew/maos.rb', 'maos.rb'), ('aur/PKGBUILD', 'PKGBUILD'),
                               ('rpm/maos.spec', 'maos.spec'), ('verify-release.py', 'verify-release.py')]:
            shutil.copyfile(ROOT/'packaging'/source, recipes/target)
        # The standalone evidence verifier is a separate story's file; its bytes here are a
        # labelled stand-in for the test only, never committed under tools/.
        evidence_verifier = self.dist/'synthetic-evidence-verifier.py'
        evidence_verifier.write_bytes(b'# synthetic stand-in for the test\n')
        with self.assertRaisesRegex(ValueError, 'crash and model report is missing'):
            assembly.assemble(self.dist, verifier_source=evidence_verifier)
        (self.dist/'maos-okr-report.json').write_bytes(b'{}\n')
        with self.assertRaisesRegex(ValueError, 'does not say whether it passed'):
            assembly.assemble(self.dist, verifier_source=evidence_verifier)
        # A failed report ships and says so: it does not hold the release (operator ruling 2026-12-31).
        (self.dist/'maos-okr-report.json').write_bytes(b'{"passed": false}\n')
        with self.assertRaisesRegex(ValueError, 'solver sources are missing'):
            assembly.assemble(self.dist, verifier_source=evidence_verifier)
        (self.dist/'maos-cvc5-sources.tar').write_bytes(b'opaque manifest-unit-test sources fixture')
        assembly.assemble(self.dist, verifier_source=evidence_verifier)
        manifest = (self.dist/'SHA256SUMS-packages').read_bytes()
        self.sign(manifest)
        names = [line.split('  ')[1] for line in manifest.decode().splitlines()]
        self.assertIn('maos-verify-evidence.py', names)
        verifier.verify(self.dist, self.pubkey, names, sums=('SHA256SUMS',))
        for name in ['verify-release.py', 'maos-verify-evidence.py', 'maos-okr-report.json', 'maos-cvc5-sources.tar', 'maos.rb', 'PKGBUILD', 'maos.spec', 'debian-recipes.tar.gz']:
            with self.subTest(asset=name):
                original = (self.dist/name).read_bytes()
                (self.dist/name).write_bytes(original+b'changed asset')
                with self.assertRaisesRegex(ValueError, 'SHA256 mismatch'):
                    verifier.verify(self.dist, self.pubkey, names)
                (self.dist/name).write_bytes(original)

    def test_review_p5_wrong_key_control_updates_outer_hash_not_trusted_key(self):
        recipes = self.dist/'recipes'
        recipes.mkdir()
        old_hash = hashlib.sha256((self.dist/'SHA256SUMS.sig').read_bytes()).hexdigest()
        for source, target in [('homebrew/maos.rb', 'maos.rb'), ('aur/PKGBUILD', 'PKGBUILD')]:
            text = (ROOT/'packaging'/source).read_text()
            (recipes/target).write_text(text.replace('@SIGNATURE_HASH@', old_hash).replace('@PUBKEY@', self.pubkey))
        forger.forge(self.dist)
        for name in ['maos.rb', 'PKGBUILD']:
            self.assertIn(self.pubkey, (recipes/name).read_text())
            self.assertNotIn(old_hash, (recipes/name).read_text())
        with self.assertRaises(Exception):
            self.verify()

    def test_review_f9_exact_tag_and_sha_excludes_another_successful_run(self):
        good = dict(id=10, run_attempt=2, head_sha='abc', head_branch='v1', event='push')
        unrelated = dict(good, id=20, head_branch='v2')
        self.assertEqual(release_run.select([good, unrelated], 'abc', 'v1'), (10, 2))
        self.assertIsNone(release_run.select([unrelated], 'abc', 'v1'))

    def test_review_f9_stale_attempt_and_failed_current_attempt_are_refused(self):
        stale = dict(id=10, run_attempt=1, head_sha='abc', head_branch='v1', event='push',
                     status='completed', conclusion='success')
        with self.assertRaisesRegex(ValueError, 'identity/attempt'):
            release_run.successful(stale, 10, 2, 'abc', 'v1')
        current = dict(stale, run_attempt=2, conclusion='failure')
        with self.assertRaisesRegex(ValueError, 'failed'):
            release_run.successful(current, 10, 2, 'abc', 'v1')
        current['conclusion'] = 'success'
        self.assertTrue(release_run.successful(current, 10, 2, 'abc', 'v1'))

    def test_hosted_1_arch_raw_ed25519_signature_is_not_openpgp(self):
        recipe = (ROOT/'packaging/aur/PKGBUILD').read_text()
        sources = next(line for line in recipe.splitlines() if line.startswith('source=('))
        names = [source.split('::', 1)[0] if '::' in source else source.rsplit('/', 1)[-1]
                 for source in shlex.split(sources[len('source=('):-1])]
        self.assertFalse(any(name.endswith(('.sig', '.asc')) for name in names), names)
        self.assertIn('SHA256SUMS.ed25519::@BASE_URL@/SHA256SUMS.sig', recipe)
        self.assertLess(recipe.index('cp SHA256SUMS.ed25519 SHA256SUMS.sig'),
                        recipe.index('python3 verify-release.py'))

    def test_hosted_1_brew_plant_removes_exact_actual_two_line_verifier(self):
        workflow = ROOT/'_bmad-output/implementation-artifacts/20-2-deb-airgap-docker-and-formula-corrections-evidence/ci/ci-20-2-verify.yml'
        assignment = next(line.strip() for line in workflow.read_text().splitlines()
                          if line.strip().startswith('pattern = '))
        context = {'route': 'brew'}
        exec(compile(ast.parse(assignment), str(workflow), 'exec'), context)
        recipe = (ROOT/'packaging/homebrew/maos.rb').read_text()
        changed, count = re.subn(context['pattern'], '', recipe, flags=re.M)
        self.assertEqual(count, 1)
        self.assertNotIn('system formula_opt_bin("python@3.14")', changed)
        self.assertNotIn('"--pubkey"', changed)
        self.assertIn('names.each { |name| bin.install', changed)
        self.assertIn('pubkey = "@PUBKEY@"', changed)
        self.assertIn('chmod 0555, names.map { |name| bin/name }', changed)
        expanded = recipe.replace('@PUBKEY@', 'a'*64).replace('@VERSION@', '0.1.0-alpha.1')
        self.assertEqual(re.subn(context['pattern'], '', expanded, flags=re.M)[1], 1)

    def test_hosted_1_arch_verifier_bypass_reaches_package_instead_of_false_exit(self):
        workflow = ROOT/'_bmad-output/implementation-artifacts/20-2-deb-airgap-docker-and-formula-corrections-evidence/ci/ci-20-2-verify.yml'
        statements = [line.strip() for line in workflow.read_text().splitlines()
                      if line.strip().startswith(('pattern = ', 'text, count=re.subn('))]
        self.assertEqual(len(statements), 2)
        recipe = aur_recipe()
        context = {'route': 'arch', 'text': recipe, 're': re}
        exec(compile(ast.parse('\n'.join(statements)), str(workflow), 'exec'), context)
        self.assertEqual(context['count'], 1)
        self.assertNotIn('python3 verify-release.py', context['text'])
        (self.dist/'PKGBUILD').write_text(context['text'])
        (self.dist/'SHA256SUMS.ed25519').write_bytes((self.dist/'SHA256SUMS.sig').read_bytes())
        result = subprocess.run(['bash', '-euc', 'source "$1"; CARCH=x86_64; prepare',
                                 'bash', str(self.dist/'PKGBUILD')],
                                cwd=self.dist, capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stdout+result.stderr)

    def test_hosted_2_arch_prepare_materializes_all_symlinked_binaries(self):
        names = [name+'-linux-amd64' for name in
                 ['maos', 'maosctl', 'maos-spirit', 'maos-registry-server',
                  'maos-wasm-runner', 'maos-policy-check', 'maos-cvc5']]
        cache = self.dist/'cache'
        stage = self.dist/'src'
        cache.mkdir()
        stage.mkdir()
        manifest = []
        for name in names:
            content = ('signed source '+name).encode()
            (cache/name).write_bytes(content)
            (stage/name).symlink_to(cache/name)
            manifest.append(f'{hashlib.sha256(content).hexdigest()}  {name}\n')
        data = ''.join(manifest).encode()
        signature = self.key.sign(hashlib.sha256(data).digest())
        # makepkg links every source into $srcdir, the manifest included.
        (cache/'SHA256SUMS').write_bytes(data)
        (stage/'SHA256SUMS').symlink_to(cache/'SHA256SUMS')
        (stage/'SHA256SUMS.sig').write_bytes(signature)
        (stage/'SHA256SUMS.ed25519').write_bytes(signature)
        with self.assertRaisesRegex(ValueError, 'not a regular artifact'):
            verifier.verify(stage, self.pubkey, names)
        recipe = aur_recipe()
        (stage/'PKGBUILD').write_text(recipe.replace('@PUBKEY@', self.pubkey))
        shutil.copyfile(ROOT/'packaging/verify-release.py', stage/'verify-release.py')
        environment = os.environ.copy()
        environment['PATH'] = str(pathlib.Path(sys.executable).parent)+':'+environment['PATH']
        result = subprocess.run(['bash', '-euc', 'source "$1"; CARCH=x86_64; prepare',
                                 'bash', str(stage/'PKGBUILD')], cwd=stage,
                                env=environment, capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stdout+result.stderr)
        self.assertTrue(all((stage/name).is_file() and not (stage/name).is_symlink()
                            for name in names + ['SHA256SUMS']))
        verifier.verify(stage, self.pubkey, names)
        regular = subprocess.run(['bash', '-euc', 'source "$1"; CARCH=x86_64; prepare',
                                  'bash', str(stage/'PKGBUILD')], cwd=stage,
                                 env=environment, capture_output=True, text=True)
        self.assertEqual(regular.returncode, 0, regular.stdout+regular.stderr)

    def test_hosted_2_brew_identity_is_process_local_and_complete(self):
        witness = (ROOT/'packaging/witness-recipe.sh').read_text()
        prelude = witness.split('brew)', 1)[1].split(';;', 1)[0]
        exports = '\n'.join(line.strip() for line in prelude.splitlines()
                            if line.strip().startswith('export GIT_'))
        environment = {key: value for key, value in os.environ.items()
                       if not key.startswith('GIT_') and key != 'EMAIL'}
        environment.update(HOME=str(self.dist), GIT_CONFIG_GLOBAL=os.devnull,
                           GIT_CONFIG_SYSTEM=os.devnull, GIT_CONFIG_NOSYSTEM='1')
        result = subprocess.run(['bash', '-euc', exports+'\n'
                                 'git -c user.useConfigOnly=true var GIT_AUTHOR_IDENT\n'
                                 'git -c user.useConfigOnly=true var GIT_COMMITTER_IDENT'],
                                cwd=self.dist, env=environment, capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stdout+result.stderr)
        self.assertEqual(result.stdout.count('maos-witness <witness@invalid>'), 2)
        self.assertNotIn('git config --global', witness)
        self.assertIn('brew audit --strict maos/verify/maos', witness)

    def test_hosted_3_brew_identity_survives_plain_git_environment_reset(self):
        witness = (ROOT/'packaging/witness-recipe.sh').read_text()
        prelude = witness.split('brew)', 1)[1].split(';;', 1)[0]
        exports = '\n'.join(line.strip() for line in prelude.splitlines()
                            if line.strip().startswith('export '))
        environment = {key: value for key, value in os.environ.items()
                       if not key.startswith(('GIT_', 'HOMEBREW_GIT_')) and key != 'EMAIL'}
        environment.update(HOME=str(self.dist), GIT_CONFIG_GLOBAL=os.devnull,
                           GIT_CONFIG_SYSTEM=os.devnull, GIT_CONFIG_NOSYSTEM='1')
        # Homebrew clears ordinary Git identity inputs before tap-new calls
        # Utils::Git.set_name_email!; test the documented HOMEBREW_* bridge.
        bridge = '''
unset GIT_AUTHOR_NAME GIT_AUTHOR_EMAIL GIT_COMMITTER_NAME GIT_COMMITTER_EMAIL
export GIT_AUTHOR_NAME="$HOMEBREW_GIT_NAME" GIT_AUTHOR_EMAIL="$HOMEBREW_GIT_EMAIL"
export GIT_COMMITTER_NAME="$HOMEBREW_GIT_COMMITTER_NAME"
export GIT_COMMITTER_EMAIL="$HOMEBREW_GIT_COMMITTER_EMAIL"
git -c user.useConfigOnly=true var GIT_AUTHOR_IDENT
git -c user.useConfigOnly=true var GIT_COMMITTER_IDENT
'''
        result = subprocess.run(['bash', '-euc', exports+'\n'+bridge],
                                cwd=self.dist, env=environment, capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stdout+result.stderr)
        self.assertEqual(result.stdout.count('maos-witness <witness@invalid>'), 2)

    def test_hosted_3_brew_audit_is_logged_blocking_and_precedes_installed_checks(self):
        witness = (ROOT/'packaging/witness-recipe.sh').read_text()
        self.assertIn('if brew audit --strict maos/verify/maos > "$scratch/audit.log" 2>&1; then',
                      witness)
        self.assertIn('cat "$scratch/audit.log"', witness)
        self.assertIn('test "$audit_status" -eq 0', witness)
        self.assertLess(witness.index('brew audit --strict maos/verify/maos'),
                        witness.index('brew test maos/verify/maos'))
        self.assertLess(witness.index('brew audit --strict maos/verify/maos'),
                        witness.index('$(brew --prefix maos)/bin'))

    def test_hosted_3_brew_strict_style_uses_multiline_checksum_word_arrays(self):
        renderer = (ROOT/'xtask/src/render_packages.rs').read_text()
        self.assertIn('=> %w[\\n', renderer)
        self.assertNotIn('hs.join(", ")', renderer)
        formula = (ROOT/'packaging/homebrew/maos.rb').read_text()
        for number, line in enumerate(formula.splitlines(), 1):
            if not line.lstrip().startswith(('url ', 'homepage ')):
                self.assertLessEqual(len(line), 118, f'line {number}: {line}')

    def test_hosted_3_brew_explicit_version_only_overrides_url_version_when_needed(self):
        formula = (ROOT/'packaging/homebrew/maos.rb').read_text()
        self.assertIn('version "@VERSION@" if Version.detect(stable.url).to_s != "@VERSION@"',
                      formula)

    def test_hosted_2_brew_metadata_and_dependencies_follow_audit_order(self):
        formula = (ROOT/'packaging/homebrew/maos.rb').read_text()
        components = re.findall(r'^  (desc|homepage|url|version|sha256|license|depends_on|skip_clean)\b',
                                formula, flags=re.M)
        self.assertEqual(components, ['desc', 'homepage', 'url', 'version', 'sha256',
                                      'license', 'depends_on', 'depends_on', 'skip_clean'])
        dependencies = re.findall(r'^  depends_on "([^"]+)"', formula, flags=re.M)
        self.assertEqual(dependencies, sorted(dependencies))

    def test_hosted_2_brew_helpers_do_not_define_class_constants(self):
        formula = (ROOT/'packaging/homebrew/maos.rb').read_text()
        self.assertNotRegex(formula, re.compile(r'^  (?:RELEASES|SUFFIX)\s*=', re.M))

    def test_hosted_2_brew_resource_urls_hashes_and_verification_order_stay_bound(self):
        formula = (ROOT/'packaging/homebrew/maos.rb').read_text()
        self.assertIn('url "@BASE_URL@/#{binary}-#{suffix}", using: :nounzip', formula)
        self.assertIn('sha256 hashes.fetch(index + 1)', formula)
        for name, filename, token in [('manifest', 'SHA256SUMS', 'SHA256SUMS_HASH'),
                                      ('signature', 'SHA256SUMS.sig', 'SIGNATURE_HASH'),
                                      ('verifier', 'verify-release.py', 'VERIFIER_HASH')]:
            block = re.search(r'  resource "'+name+r'" do\n(.*?)\n  end', formula, flags=re.S)
            self.assertIsNotNone(block, name)
            self.assertIn('url "@BASE_URL@/'+filename+'", using: :nounzip', block[1])
            self.assertIn('sha256 "@'+token+'@"', block[1])
        self.assertLess(formula.index('system formula_opt_bin("python@3.14")'),
                        formula.index('names.each { |name| bin.install'))

    def test_hosted_4_brew_uses_public_formula_path_helper(self):
        formula = (ROOT/'packaging/homebrew/maos.rb').read_text()
        self.assertIn('system formula_opt_bin("python@3.14")/"python3.14", "verify-release.py",',
                      formula)
        self.assertNotIn('Formula["python@3.14"].opt_bin', formula)

    def test_hosted_4_brew_expanded_tokens_fit_strict_audit_width(self):
        formula = (ROOT/'packaging/homebrew/maos.rb').read_text()
        values = {name: 'a'*64 for name in
                  ['PUBKEY', 'SHA256SUMS_HASH', 'SIGNATURE_HASH', 'VERIFIER_HASH']}
        values.update(VERSION='0.1.0-alpha.1',
                      BASE_URL='https://github.com/lunarpulse/maos/releases/download/v0.1.0-alpha.1',
                      BREW_RELEASES='    "linux-amd64" => %w[\n'+
                      '\n'.join('      '+'a'*64 for _ in range(7))+'\n    ],',
                      CVC5_COPYING_INDENTED=''.join(
                          '      '+line+'\n' if line.strip() else '\n'
                          for line in (ROOT/'packaging/licenses/cvc5-COPYING').read_text(encoding='utf-8').splitlines()))
        for name, value in values.items():
            formula = formula.replace('@'+name+'@', value)
        self.assertNotRegex(formula, r'@[A-Z_]+@')
        for number, line in enumerate(formula.splitlines(), 1):
            if not line.lstrip().startswith(('url ', 'homepage ')):
                self.assertLessEqual(len(line), 118, f'line {number}: {line}')
        self.assertIn('    pubkey = "'+'a'*64+'"', formula)
        self.assertIn('"--pubkey", pubkey, *[*names, "maos-cvc5"].map', formula)

    def test_hosted_4_brew_sets_executable_mode_without_changing_signed_bytes(self):
        formula = (ROOT/'packaging/homebrew/maos.rb').read_text()
        chmod = re.search(r'^    chmod (0[0-7]{3}), names\.map \{ \|name\| bin/name \}$',
                          formula, flags=re.M)
        self.assertIsNotNone(chmod)
        self.assertLess(formula.index('names.each { |name| bin.install'), chmod.start())
        self.assertIn('skip_clean "bin/maos", "bin/maosctl", "bin/maos-spirit", '
                      '"bin/maos-registry-server", "bin/maos-wasm-runner",\n'
                      '             "bin/maos-policy-check", "libexec/maos/cvc5"', formula)
        names = re.search(r'^    names = %w\[([^\]]+)\]', formula, flags=re.M)[1].split()
        self.assertEqual(names, ['maos', 'maosctl', 'maos-spirit', 'maos-registry-server',
                                 'maos-wasm-runner', 'maos-policy-check'])
        paths = [self.dist/name for name in names]
        hashes = {}
        for path in paths:
            path.write_bytes(('signed bytes for '+path.name).encode())
            path.chmod(0o644)
            self.assertFalse(os.access(path, os.X_OK))
            hashes[path] = hashlib.sha256(path.read_bytes()).digest()
        self.sign(''.join(f'{hashes[path].hex()}  {path.name}\n' for path in paths).encode())
        verifier.verify(self.dist, self.pubkey, names)
        # Exercise the formula's extracted mode against real 0644 files.
        # This is a POSIX mode/byte control, not a local Ruby install witness.
        result = subprocess.run(['chmod', chmod[1], *map(str, paths)],
                                capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stdout+result.stderr)
        for path in paths:
            self.assertEqual(path.stat().st_mode & 0o777, 0o555)
            self.assertTrue(os.access(path, os.X_OK))
            self.assertEqual(hashlib.sha256(path.read_bytes()).digest(), hashes[path])
        verifier.verify(self.dist, self.pubkey, names)

    def test_hosted_4_brew_test_matches_maos_cli_version_output(self):
        formula = (ROOT/'packaging/homebrew/maos.rb').read_text()
        verbs = (ROOT/'crates/maos-bin/src/verbs.rs').read_text()
        self.assertIn('assert_match "maos", shell_output("#{bin}/maos --version")', formula)
        self.assertIn('writeln!(out, "maos {}", env!("CARGO_PKG_VERSION"))', verbs)


if __name__ == '__main__':
    unittest.main()
