# SPDX-License-Identifier: GPL-3.0-or-later
"""Exercise the actual shell installer with isolated release/network fixtures."""
import hashlib,json,os
from pathlib import Path
import subprocess,sys,tempfile,unittest
ROOT=Path(__file__).resolve().parents[2]
class InstallerTests(unittest.TestCase):
    def run_installer(self, *, existing=False, override=None, manifest_url='https://fixture.invalid/game.apk', desktop='legacy', tags=None, graphical=False):
        with tempfile.TemporaryDirectory(prefix='clbb-installer-test-')as temp:
            p=Path(temp);bin=p/'bin';bin.mkdir();home=p/'home';home.mkdir();install=p/'installation'
            if existing:
                (install/'state/game').mkdir(parents=True);(install/'state/game/base.apk').write_bytes(b'preserved');(install/'current/distribution').mkdir(parents=True);(install/'current/distribution/native_libs.py').write_text('print(\"native preparation fixture\")\n')
            helper=p/'manager'
            helper.write_text('#!'+sys.executable+'\nimport json,os,sys\nfrom pathlib import Path\np=Path(os.environ["CLBB_FIXTURE"])\nwith (p/"calls").open("a")as f:f.write(json.dumps(sys.argv[1:])+"\\n")\nprint("{}")\n')
            if graphical:
                release = install / 'current'
                (release / 'distribution').mkdir(parents=True, exist_ok=True)
                (release / 'distribution/apk-help.txt').write_text('fixture')
                (release / 'bin').mkdir()
                manager = release / 'bin/clbb-manager'
                manager.write_text(helper.read_text() + """
if sys.argv[1:] == ['--first-run']:
    if os.environ.get('CLBB_FIXTURE_CANCEL'):
        raise SystemExit(2)
    game = Path(os.environ['CLBB_INSTALL_ROOT']) / 'state/game'
    game.mkdir(parents=True)
    (game / 'base.apk').write_bytes(b'fixture')
""")
                manager.chmod(0o755)
                launcher = release / 'bin/clbb-launcher'
                launcher.write_text("#!/bin/sh\necho '[\"launched\"]' >> \"$CLBB_FIXTURE/calls\"\n")
                native = release / 'bin/clbb-native-libraries'
                native.write_text('#!/bin/sh\nexit 0\n')
                native.chmod(0o755)
                launcher.chmod(0o755)
            digest=hashlib.sha256(helper.read_bytes()).hexdigest()
            (p/'desktop_entry.py').write_text('print("desktop registration fixture")\n')
            if desktop != 'legacy':
                packaged=install/'current/distribution/desktop_entry.py'
                packaged.parent.mkdir(parents=True,exist_ok=True)
                packaged.write_text('print("packaged desktop helper executed")\n')
            if desktop == 'registered':
                entry=home/'.local/share/applications/org.clbb.CLBB.desktop'
                entry.parent.mkdir(parents=True);entry.write_text('[Desktop Entry]\nName=CLBB\n')
            (p/'SHA256SUMS').write_text(digest+'  clbb-manager-linux-x86_64\n')
            (p/'releases.json').write_text(json.dumps(tags if tags is not None else [{'tag_name':'v0.1.0-alpha.3','draft':False}]))
            (p/'game-apk.json').write_text(json.dumps({'package':'com.mobile.legends','download_url':manifest_url,'sha256':'a'*64}))
            curl=bin/'curl';curl.write_text('#!'+sys.executable+'''\nimport os,sys,shutil
from pathlib import Path
args=sys.argv[1:];p=Path(os.environ['CLBB_FIXTURE']);url=next(a for a in args if a.startswith('https://'))
with (p/'requests').open('a')as f:f.write(url+'\\n')
name='desktop_entry.py'if url.endswith('/desktop_entry.py')else 'releases.json'if '/api.github.com/'in url else 'game-apk.json'if url.endswith('/game-apk.json')else 'SHA256SUMS'if url.endswith('/SHA256SUMS')else 'manager'
flag='--output'if '--output'in args else '-o';shutil.copyfile(p/name,args[args.index(flag)+1])
''');curl.chmod(0o755)
            for tool,text in [('pacman','exit 0'),('id','echo 1000')]:
                f=bin/tool;f.write_text('#!/bin/sh\n'+text+'\n');f.chmod(0o755)
            env=os.environ.copy()
            for key in ['CLBB_APK_FILE','CLBB_APK_URL','CLBB_APK_SHA256','CLBB_INSTALL_GAME','CLBB_STATE_ROOT']:env.pop(key,None)
            env.update(HOME=str(home),XDG_DATA_HOME=str(home/'.local/share'),XDG_STATE_HOME=str(home/'.local/state'),CLBB_INSTALL_ROOT=str(install),CLBB_FIXTURE=str(p),PATH=str(bin)+':'+env['PATH']);env.update(override or {})
            if graphical:
                env['DISPLAY'] = ':fixture'
            result=subprocess.run(['sh',str(ROOT/'install.sh')],env=env,capture_output=True,text=True,timeout=10)
            calls=[json.loads(line)for line in (p/'calls').read_text().splitlines()]if(p/'calls').exists()else[]
            requests=(p/'requests').read_text().splitlines()if(p/'requests').exists()else[]
            preserved=(install/'state/game/base.apk').read_bytes()if existing else None
            return result,calls,requests,preserved
    def test_clean_install_automatically_requests_apk_import(self):
        result,calls,requests,_=self.run_installer();self.assertEqual(result.returncode,0,result.stderr)
        self.assertEqual(calls,[['--install'],['--import-game-url','https://fixture.invalid/game.apk','a'*64]])
        self.assertTrue(any(url.endswith('/game-apk.json')for url in requests))
    def test_graphical_setup_launches_after_import_and_can_be_cancelled(self):
        for env, launches in (({}, True), ({'CLBB_AUTOSTART':'0'}, False), ({'CLBB_FIXTURE_CANCEL':'1'}, False)):
            with self.subTest(env=env):
                result, calls, requests, _ = self.run_installer(graphical=True, override=env)
                self.assertEqual(result.returncode, 0, result.stderr)
                expected = [['--install'], ['--first-run']]
                if launches:
                    expected.append(['launched'])
                self.assertEqual(calls, expected)
                self.assertFalse(any(url.endswith('/game-apk.json') for url in requests))
    def test_bootstrap_selects_beta_over_alpha_and_skips_drafts(self):
        tags = [{'tag_name': tag, 'draft': draft} for tag, draft in (
            ('v0.1.0', True), ('v0.1.0-beta.2', True),
            ('v0.1.0-beta.1', False), ('v0.1.0-alpha.81', False))]
        result, calls, requests, preserved = self.run_installer(existing=True, tags=tags)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(calls, [['--install']])
        self.assertEqual(preserved, b'preserved')
        self.assertTrue(any('/v0.1.0-beta.1/clbb-manager-linux-x86_64' in u for u in requests))
    def test_existing_game_is_preserved_without_a_game_download(self):
        result,calls,requests,preserved=self.run_installer(existing=True);self.assertEqual(result.returncode,0,result.stderr)
        self.assertEqual(calls,[['--install']]);self.assertEqual(preserved,b'preserved');self.assertFalse(any(url.endswith('/game-apk.json')for url in requests))
    def test_game_download_can_be_disabled(self):
        result,calls,_,_=self.run_installer(override={'CLBB_INSTALL_GAME':'0'});self.assertEqual(result.returncode,0,result.stderr);self.assertEqual(calls,[['--install']])
    def test_shortcut_registration_uses_the_installed_release(self):
        for desktop in ('registered','missing','legacy'):
            with self.subTest(desktop=desktop):
                result,_,requests,_=self.run_installer(override={'CLBB_INSTALL_GAME':'0'},desktop=desktop)
                self.assertEqual(result.returncode,0,result.stderr)
                self.assertEqual(any(url.endswith('/desktop_entry.py') for url in requests),desktop=='legacy')
                self.assertEqual('packaged desktop helper executed' in result.stdout,desktop=='missing')
    def test_missing_local_apk_fails_before_network_or_install(self):
        result,calls,requests,_=self.run_installer(override={'CLBB_APK_FILE':'/clbb/does-not-exist.apk'});self.assertNotEqual(result.returncode,0);self.assertEqual(calls,[]);self.assertEqual(requests,[]);self.assertIn('APK file not found',result.stderr)
    def test_non_https_default_source_is_rejected(self):
        result,calls,_,_=self.run_installer(manifest_url='http://fixture.invalid/game.apk');self.assertNotEqual(result.returncode,0);self.assertEqual(calls,[['--install']]);self.assertIn('Invalid game download URL',result.stdout+result.stderr)
if __name__=='__main__':unittest.main()
