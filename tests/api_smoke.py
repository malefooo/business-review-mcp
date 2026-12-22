"""Black-box stdio + loopback model acceptance. Run with the binary path as argv[1]."""
import json, os, subprocess, sys, tempfile, threading, time
from pathlib import Path
from http.server import BaseHTTPRequestHandler, HTTPServer

exe = str(Path(sys.argv[1]).resolve())
graph = [['A'], ['A'], []]
flow = dict(requirements={'R':'write'}, gaps=[], current=graph, target=graph,
            nodes={'A':['store','in','out','error','write','old','new','modify',['R'],['seed/x.rs:1-1']]})
row = ['ok','reason','check',['E1']]
review = dict(nodes={'A':row+[['P']]}, edits={'P':row}, tests={'R':'write and read'})
grade = {'case':{'P':[True,'checked']}}
scout = [dict(symbol='ReserveTicket',path='seed/x.rs',reason='consumer')]
answers = [scout,'forward','backward','failure',flow,'sealed',review,
           'sealed',review,'criteria',grade,grade,{'case':{'P':'revised'}},grade,
           'forward','backward','failure',flow]

class Handler(BaseHTTPRequestHandler):
    def log_message(self,*args): pass
    def do_POST(self):
        req = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        anth = self.path == '/v1/messages'
        assert anth == self.server.anth
        assert anth or self.path == '/v1/chat/completions'
        assert req['model']=='only-model'
        assert (self.headers['x-api-key'] if anth else self.headers['Authorization']) == ('dummy' if anth else 'Bearer dummy')
        msgs = req['messages'][0 if anth else 1:]
        assert len(msgs) in (1,3)
        n = len(self.server.history)
        if len(msgs)==1:
            text=msgs[0]['content']
            self.server.history.append(text)
            assert ('PLAN_SECRET' in text)==(n in (6,8,10,11,12)), (n,text)
            assert ('RUBRIC_SECRET' in text)==(n in (11,13))
            assert ('reader' in text)==(1<=n<=8)
            assert 'private_file' not in text
            args = {'path':'case/' if 9<=n<=13 else 'seed/'}
            if anth:
                out = dict(content=[dict(type='tool_use',id='t',name='read_source',input=args)])
            else:
                msg=dict(role='assistant',content=None,tool_calls=[dict(type='function',id='t',function=dict(name='read_source',arguments=json.dumps(args)))])
                out = dict(choices=[dict(message=msg)])
        else:
            assert msgs[0]['content']==self.server.history[-1]
            assert 'ReserveTicket' in str(msgs[-1]) and 'private_file' not in str(msgs[-1])
            value = answers[n-1]
            answer = value if isinstance(value,str) else json.dumps(value)
            out = dict(content=[dict(type='text',text=answer)]) if anth else dict(choices=[dict(message=dict(role='assistant',content=answer))])
        self.send_response(200)
        self.send_header('Content-Type','application/json')
        self.end_headers()
        self.wfile.write(json.dumps(out).encode())

def trial(tmp, server):
    state=tmp/'state'
    runs=state/'.runs'
    catalog=runs/'catalogs'
    catalog.mkdir(parents=True)
    def repo(name):
        p=tmp/name
        p.mkdir()
        (p/'x.rs').write_text('ReserveTicket()')
        (p/'secret.rs').write_text('private_file')
        def git(*args):
            return subprocess.check_output(['git',*args],cwd=p,text=True).strip()
        git('init','-q')
        git('add','.')
        git('-c','user.name=test','-c','user.email=test@example.org','commit','-qm','seed')
        return dict(commit=git('rev-parse','HEAD'),paths=['x.rs'])
    seed=repo('seed')
    (catalog/'example.json').write_text(json.dumps(dict(reader=repo('reader'))))
    config=tmp/'config.toml'
    config.write_text(f"""[workspace]
root='{tmp}'
state_dir='{state}'
[model]
provider='{"anthropic" if server.anth else "openai-compatible"}'
base_url='http://127.0.0.1:{server.server_port}/v1'
api_key_env='BRM_TEST'
model='only-model'
""")
    env=dict(os.environ,BRM_CONFIG=str(config),BRM_TEST='dummy')
    env.pop('CODEX_HOME',None)
    env.pop('BRM_CHILD_SETTINGS',None)
    def start():
        return subprocess.Popen([exe,'mcp'],env=env,cwd=tmp,text=True,stdin=subprocess.PIPE,stdout=subprocess.PIPE)
    proc=start()
    def rpc(i,method,params):
        req=dict(jsonrpc='2.0',method=method,params=params)
        if i:req['id']=i
        print(json.dumps(req),file=proc.stdin,flush=True)
        if i:return json.loads(proc.stdout.readline())
    def init():
        rpc(1,'initialize',dict(protocolVersion='2025-06-18',capabilities={},clientInfo=dict(name='fixture',version='1')))
        rpc(None,'notifications/initialized',{})
        assert len(rpc(2,'tools/list',{})['result']['tools'])==10
    def call(name,**args):
        result=rpc(3,'tools/call',dict(name='business_'+name,arguments=args))
        assert 'result' in result,result
        return result['result']['structuredContent']
    def wait(run,file):
        for _ in range(400):
            if (runs/run/file).exists():return
            time.sleep(.05)
        raise RuntimeError([p.read_text() for p in (runs/run).rglob('job.log')])
    try:
        init()
        base=dict(request='write',repos={'seed':seed})
        plan={'P':'PLAN_SECRET'}
        run=call('review',**base,catalog='example',plan=plan)['run_id']
        wait(run,'result/report.json')
        assert call('list',run_id=run)['status']=='completed'
        assert call('verify',run_id=run)['verified']
        again=call('recheck',run_id=run,plan=plan)['run_id']
        wait(again,'result/report.json')
        call('compare',run_id=again)
        case=dict(request='write',plan=plan,group='trial',material='ReserveTicket()',rubric={'P':dict(bad=True,criterion='RUBRIC_SECRET')})
        ev=call('evaluate',cases={'case':case})['run_id']
        wait(ev,'evaluate/seal.json')
        for stage in ['correct','validate']:
            call(stage,run_id=ev)
            wait(ev,stage+'/seal.json')
        assert call('metrics',run_ids=[ev])['total']['correction']==1
        single=call('flow',**base)['run_id']
        wait(single,'result/report.json')
        assert call('verify',run_id=single)['verified']
        assert len(server.history)==len(answers)
        assert not any('dummy' in p.read_text() for p in runs.rglob('*.json'))
        proc.stdin.close()
        proc.wait(timeout=5)
        config.write_text(config.read_text().replace('only-model','different'))
        proc=start()
        init()
        res=rpc(4,'tools/call',dict(name='business_recheck',arguments=dict(run_id=run,plan=plan)))
        assert 'model or workspace changed' in res['error']['message']
        print('PASS', 'anthropic' if server.anth else 'openai-compatible',len(answers),'isolated sessions, 10 tools')
    finally:
        proc.stdin.close()
        proc.wait(timeout=5)
        proc.stdout.close()

for anth in (False,True):
    with HTTPServer(('127.0.0.1',0), Handler) as server, tempfile.TemporaryDirectory() as d:
        server.anth,server.history=anth,[]
        threading.Thread(target=server.serve_forever,daemon=True).start()
        try:trial(Path(d),server)
        finally:server.shutdown()
