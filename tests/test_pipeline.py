"""Exercise fixed-commit projection, schema conversion and round isolation offline."""
import json
import runpy
import subprocess
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]


class Pipeline(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.workspace = Path(tmp.name)
        self.repo = self.workspace / 'sample'
        self.repo.mkdir()
        self.root = self.workspace / 'out'
        self.root.mkdir()
        self.tmp = self.workspace / 'temp'
        self.tmp.mkdir()
        self.git('init', '-q')
        (self.repo / 'x.rs').write_text('original\n')
        (self.repo / 'other.rs').write_text('not authorized')
        self.git('add', '.')
        self.git('-c', 'user.name=test', '-c', 'user.email=test@example.org',
                 'commit', '-qm', 'test')
        self.commit = self.git('rev-parse', 'HEAD').strip()
        (self.repo / 'x.rs').write_text('working copy')
        self.request = self.workspace / 'input.json'
        self.data = {'request': 'test', 'repos': {'sample': {'commit': self.commit, 'paths': ['x.rs']}}}
        self.request.write_text(json.dumps(self.data))
        self.p = runpy.run_path(str(REPO/'src/pipeline.py'), init_globals={
            'root': self.root, 'workspace': self.workspace,
            'discover': runpy.run_path(str(REPO/'src/discovery.py'))['discover'],
            'validate_flow': runpy.run_path(str(REPO/'skills/business-flow/scripts/validate_flow.py'))['validate'],
            'validate_review': runpy.run_path(str(REPO/'skills/business-plan-review/scripts/validate_review.py'))['validate']})
        self.p['snapshot'](self.request, self.tmp)

    def git(self, *args):
        return subprocess.check_output(['git', *args], cwd=self.repo, text=True)

    def test_snapshot_scope(self):
        self.assertEqual(json.loads((self.tmp/'sources.json').read_text()), {'sample/x.rs': 'original\n'})

    def test_reject_paths_and_plan(self):
        for key, value in [('commit', 'HEAD'), ('paths', ['../x']), ('paths', [':(glob)*'])]:
            self.data['repos']['sample'][key] = value
            self.request.write_text(json.dumps(self.data))
            with self.assertRaises(ValueError):
                self.p['snapshot'](self.request, self.tmp)
            self.data['repos']['sample'][key] = self.commit if key=='commit' else ['x.rs']
        self.data['plan'] = 'contaminated'
        self.request.write_text(json.dumps(self.data))
        with self.assertRaises(ValueError):
            self.p['snapshot'](self.request, self.tmp)

    def test_supplement_only_authorized_literal_files(self):
        seed = self.repo
        self.repo = self.workspace / 'reader'
        self.repo.mkdir()
        self.git('init', '-q')
        for rel in ('src/[locale]/x.ts','src/l/x.ts','private/x.ts'):
            f = self.repo / rel
            f.parent.mkdir(parents=True)
            f.write_text('Original()')
        (self.repo/'src/link.rs').symlink_to('../private/x.ts')
        self.git('add','.')
        self.git('-c','user.name=test','-c','user.email=test@example.org','commit','-qm','reader')
        rev = self.git('rev-parse','HEAD').strip()
        (self.repo/'src/[locale]/x.ts').write_text('work tree only')
        catalog = self.workspace/'catalog.json'
        catalog.write_text(json.dumps({'reader':dict(commit=rev,paths=['src/[locale]','src/link.rs']),
            'sample':dict(commit=self.commit,paths=['other.rs'])}))
        req = dict(path='sample/x.rs',symbol='original',reason='callers')
        (self.root/'scout.json').write_text(json.dumps(dict(session=dict(analysis=json.dumps([req])))))
        self.p['supplement'](self.tmp,catalog)
        self.assertEqual(json.loads((self.tmp/'sources.json').read_text()),
                         {'sample/x.rs':'original\n','reader/src/[locale]/x.ts':'Original()'})
        self.assertEqual(json.loads((self.root/'discovery.json').read_text())['added'],
                         {'reader':['src/[locale]/x.ts']})
        self.repo = seed

    def test_rounds(self):
        def session(directory, role, output, thread):
            (directory/(role+'.json')).write_text(json.dumps({
                'session': {'thread_id':thread,'analysis':json.dumps(output)}, 'receipts':[{},{}]}))
        graph = [['A'],['A'],[]]
        node = ['reader','key','row','fail','reason','lookup','lookup','reuse',['R'],['sample/x.rs:1-1']]
        for r in ['F','B','C']:
            session(self.root,r,'note',r)
        session(self.root,'I',dict(requirements={'R':'test'},gaps=[],nodes={'A':node},
                                   current=graph,target=graph),'I')
        self.p['freeze'](self.tmp)
        for i,status in enumerate(['missing','ok'],1):
            d = self.root/f'round-{i}'
            d.mkdir()
            (d/'plan.json').write_text(json.dumps({'P':'candidate '+str(i)}))
            session(d,'R1','check',f'blind-{i}')
            row = [status,'because','check',['E1']]
            session(d,'R2',dict(nodes={'A':row+[['P']]},edits={'P':row},tests={'R':'test'}),f'test-{i}')
            self.p['matrix'](d)
        self.p['finish'](2)
        result=json.loads((self.root/'report.json').read_text())
        self.assertEqual([r[1] for r in result['rounds']],['block','pass'])
        self.assertIn('P',result['differences'][0]['edits'])
        session(d,'R1','check','blind-1')
        with self.assertRaises(ValueError):
            self.p['finish'](2)
