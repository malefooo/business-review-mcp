"""Trusted conversion from isolated agent outputs to the two skill formats."""
import sys, hashlib, json, re, subprocess
from pathlib import Path

def require_valid(value, reason):
    if not value:
        raise ValueError(reason)

def read(path):
    return json.loads(path.read_bytes())

def save(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2))

def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()

def analysis(path):
    text = read(path)['session']['analysis']
    return json.loads(text)

def git(repo, *args):
    return subprocess.check_output(['git','--no-replace-objects',*args],cwd=repo)

def snapshot(request, temp):
    data = read(request)
    require_valid(set(data)=={'request','repos'} and data['request'].strip(), 'expected request and repos')
    sources = load_sources(data['repos'])
    write_snapshot(data, sources, temp)

def load_sources(repos):
    sources = {}
    for name, cfg in repos.items():
        repo = (workspace/name).resolve()
        commit = cfg['commit']
        require_valid(re.fullmatch(r'[a-zA-Z0-9_-][.a-zA-Z0-9_-]*',name) and repo.parent==workspace and repo.name==name and (repo/'.git').exists(), 'invalid repo')
        require_valid(re.fullmatch('[0-9a-f]{40}',commit) and git(repo,'cat-file','-t',commit)==b'commit\n','invalid commit')
        require_valid(set(cfg)=={'commit','paths'} and cfg['paths'] and all(isinstance(x,str) and x and not x.startswith((':','/')) and '..' not in x and not any(c in x for c in '*?') for x in cfg['paths']), 'explicit paths required')
        tree = git(repo,'--literal-pathspecs','ls-tree','-rz',commit,'--',*cfg['paths'])
        blobs=[]
        for row in tree.split(b'\0'):
            if not row: continue
            meta, path=row.decode().split('\t',1)
            mode,kind,oid=meta.split()
            if mode not in ('100644','100755') or not path.endswith(('.rs','.go','.py','.ts','.tsx','.js','.sol','.java','.cpp','.c','.h','.proto','.sql','.md','.toml')): continue
            blobs.append((name+'/'+path,oid))
        require_valid(blobs, 'empty snapshot')
        proc=subprocess.run(['git','--no-replace-objects','cat-file','--batch'],cwd=repo,input=''.join(oid+'\n' for _,oid in blobs).encode(),stdout=subprocess.PIPE,check=True)
        offset=0
        for path,oid in blobs:
            header=proc.stdout.index(b'\n',offset)
            size=int(proc.stdout[offset:header].split()[-1])
            offset=header+1
            sources[path]=proc.stdout[offset:offset+size].decode()
            offset+=size+1
    require_valid(sources,'no sources')
    return sources

def write_snapshot(data,sources,temp):
    save(temp/'sources.json',sources)
    save(root/'request.json',data)
    save(root/'snapshot.json',{'files':len(sources),'sha256':sha(temp/'sources.json')})

def supplement(temp, catalog):
    data = read(root/'request.json')
    seed = read(temp/'sources.json')
    pool = read(catalog)
    require_valid(isinstance(pool,dict) and 0 < len(pool) <= 32, 'invalid catalog')
    def candidates():
        for name,cfg in sorted(pool.items()):
            if name not in data['repos']:
                yield name, load_sources({name:cfg})
    result = discover(seed, analysis(root/'scout.json'), candidates())
    result.update(seed=list(data['repos']), catalog_sha256=sha(catalog))
    for name, paths in result['added'].items():
        data['repos'][name] = dict(commit=pool[name]['commit'], paths=paths)
    save(root/'discovery.json',result)
    write_snapshot(data,load_sources(data['repos']),temp)

def freeze(temp):
    data=read(root/'request.json')
    src=read(temp/'sources.json')
    raw=analysis(root/'I.json')
    evidence,ids,nodes={},{},{}
    for key,row in raw['nodes'].items():
        node=dict(zip('component input output failure reason current target action needs refs'.split(),row,strict=True))
        refs=[]
        for ref in node['refs']:
            path,span=ref.rsplit(':',1)
            a,b=map(int,span.split('-'))
            repo,rel=path.split('/',1)
            lines=src[path].encode().splitlines(True)
            require_valid(1<=a<=b<=len(lines), ref)
            eid=ids.setdefault(ref,'E'+str(len(ids)+1))
            evidence[eid]=dict(repo=repo,path=rel,start=a,end=b,commit=data['repos'][repo]['commit'],sha256=hashlib.sha256(b''.join(lines[a-1:b])).hexdigest())
            refs.append(eid)
        node['refs']=refs
        nodes[key]=node
    flow=dict(request=data['request'],requirements=raw['requirements'],gaps=raw['gaps'],nodes=nodes,evidence=evidence)
    md=['# 独立业务视图',data['request'],*raw['requirements'].values(),*raw['gaps']]
    for layer,title in [('current','现状'),('target','目标'),('diff','差异')]:
        graph=dict(zip(['starts','ends','edges'],raw['target' if layer=='diff' else layer],strict=True))
        if layer!='diff':flow[layer]=graph
        md+=['## '+title,'```mermaid','flowchart TD']
        for k,v in nodes.items():
            label=v['action' if layer=='diff' else layer]
            if label:md.append(f'{k}["{k} {v["component"]} · {label}"]')
        for a,b,c in graph['edges']:md.append(f'{a} -->|{c}| {b}')
        md.append('```')
    validate_flow(flow,workspace)
    for k,n in nodes.items():md.append(f'- {k} {n["input"]} → {n["output"]}。{n["failure"]}。{n["reason"]}。{" ".join(n["refs"])}')
    for ref,eid in ids.items():md.append(f'- {eid} {ref}')
    save(root/'flow.json',flow)
    (root/'flow.sha256').write_text(sha(root/'flow.json'))
    (root/'flow.md').write_text('\n'.join(md))

def matrix(directory):
    raw=analysis(directory/'R2.json')
    flow=read(root/'flow.json')
    review=dict(flow_sha256=sha(root/'flow.json'),plan_sha256=sha(directory/'plan.json'),tests=raw['tests'],nodes={},edits={})
    require_valid(review['flow_sha256']==(root/'flow.sha256').read_text(),'flow drift')
    verdict='insufficient' if flow['gaps'] else 'pass'
    for group in ['nodes','edits']:
        for k,row in raw[group].items():
            item=dict(zip(['status','reason','check','refs']+(['links'] if group=='nodes' else []),row,strict=True))
            if group=='edits':item['links']=[a for a,b in review['nodes'].items() if k in b['links']]
            if item['status'] in ('missing','wrong','extra'):verdict='block'
            if item['status']=='unknown' and verdict=='pass':verdict='insufficient'
            review[group][k]=item
    review['verdict']=verdict
    validate_review((root/'flow.json').read_bytes(),(directory/'plan.json').read_bytes(),review)
    save(directory/'review.json',review)
    md=['# 独立方案评审 · '+verdict]
    for group in ['edits','nodes']:
        md.append('## '+('修改项' if group=='edits' else '流程节点'))
        for k,r in review[group].items():md.append(f'- **{k} · {r["status"]}** {r["reason"]} {r["check"]} （{" ".join(r["refs"])}）')
    (directory/'review.md').write_text('\n'.join(md+['## 建议测试']+list(raw['tests'].values())))
    print(directory,verdict)

def finish(count):
    sessions={}
    for f in root.rglob('*.json'):
        if f.stem not in ['F','B','C','I','R1','R2']:continue
        row=read(f)
        sessions[str(f.relative_to(root))]=dict(thread=row['session']['thread_id'],searches=len(row['receipts'])-1,sha256=sha(f))
    require_valid(len(sessions)==len({r['thread'] for r in sessions.values()})==4+2*count,'bad session count')
    rounds=[]
    for i in range(1,count+1):
        d=root/f'round-{i}'
        r=read(d/'review.json')
        validate_review((root/'flow.json').read_bytes(),(d/'plan.json').read_bytes(),r)
        rounds.append(r)
    diffs=[]
    for a,b in zip(rounds,rounds[1:]):
        diffs.append({group:{k:[a[group].get(k),b[group].get(k)] for k in sorted(set(a[group])|set(b[group])) if a[group].get(k)!=b[group].get(k)} for group in ['nodes','edits']})
    audit={}
    if (root/'discovery.json').exists():
        scout=read(root/'scout.json')['session']['thread_id']
        require_valid(scout and scout not in {r['thread'] for r in sessions.values()},'scout reused')
        audit['discovery']={k:sha(root/k) for k in ['scout.json','discovery.json','request.json']}
    save(root/'report.json',dict(**audit,sessions=sessions,flow_sha256=sha(root/'flow.json'),rounds=[(r['plan_sha256'],r['verdict']) for r in rounds],differences=diffs))

def checkpoint(folder, destination):
    """Extract only fully validated phases from an interrupted run."""
    import shutil
    global root
    root = destination
    root.mkdir(mode=0o700)
    for f in ['request.json','snapshot.json','F.json','B.json','C.json','I.json',
              'flow.json','flow.md','flow.sha256']:
        shutil.copyfile(folder/f,root/f)
    if (folder/'discovery.json').exists():
        for f in ['scout.json','discovery.json']:
            shutil.copyfile(folder/f,root/f)
    count=0
    while (folder/f'round-{count+1}'/'review.json').is_file():
        count+=1
        sub=f'round-{count}'
        (root/sub).mkdir()
        for f in ['R1.json','R2.json','plan.json','review.md','review.json']:
            shutil.copyfile(folder/sub/f,root/sub/f)
    finish(count)
    try:
        verify_run(destination)
    except Exception:
        (destination/'report.json').unlink(missing_ok=True)
        raise

def verify_run(folder):
    """Replay conversions without asking a model, writing only in a private temp dir."""
    import tempfile, shutil
    global root
    report=read(folder/'report.json')
    with tempfile.TemporaryDirectory() as tmp:
        root=Path(tmp)
        snapshot(folder/'request.json',root)
        require_valid(read(root/'snapshot.json')==read(folder/'snapshot.json'),'snapshot drift')
        identities=set()
        def copy_session(rel,role):
            original=folder/rel
            row=read(original)
            item=row['session']
            receipts=row['receipts']
            perms=receipts[0]['checks']
            allowed={'view','plan','expectations'} if role=='R2' else {'view'}
            keys={'view','plan','expectations','history','sibling','score','index'}
            require_valid(perms=={k:('allowed' if k in allowed else 'denied') for k in keys},'role leak')
            identities.add((item.get('backend','codex'),item.get('config_id'),item.get('model')))
            require_valid(len(identities)==1, 'review model changed')
            if item.get('backend')=='api':
                require_valid(row['probe']=={'isolation':'role_messages'} and row['preview']['servers']==['read_source']
                              and item['model'] and item['config_id'],'api isolation')
            else:
                require_valid(row['probe']['sandbox']=='pass' and row['preview']['servers']==['review'],'isolation')
            require_valid(item['role']==receipts[0]['role']==role and item['thread_id'] and len(receipts)>1 and any(r['hits'] for r in receipts[1:]),'session missing')
            require_valid(hashlib.sha256(item['analysis'].encode()).hexdigest()==item['digest'],'answer drift')
            require_valid(item['plan_control']==('matched' if role=='R2' else 'denied'),'plan phase')
            shutil.copyfile(original,root/rel)
            return row
        require_valid(('discovery' in report) == (folder/'discovery.json').exists(), 'missing discovery audit')
        if 'discovery' in report:
            copy_session('scout.json','F')
            shutil.copyfile(folder/'discovery.json',root/'discovery.json')
            verify_discovery(read(root/'sources.json'), read(root/'request.json')['repos'],
                             analysis(root/'scout.json'), read(root/'discovery.json'))
        for role in ('F','B','C','I'):
            copy_session(role+'.json',role)
        freeze(root)
        for key in ['flow.json','flow.sha256','flow.md']:
            require_valid(sha(root/key)==sha(folder/key),key+' drift')
        for i in range(1,len(report['rounds'])+1):
            sub=Path(f'round-{i}')
            (root/sub).mkdir()
            first=copy_session(sub/'R1.json','R1')
            second=copy_session(sub/'R2.json','R2')
            require_valid(first['session']['digest']==second['receipts'][0]['material_hashes']['expectations'],'blind criteria drift')
            shutil.copyfile(folder/sub/'plan.json',root/sub/'plan.json')
            matrix(root/sub)
            for key in ['review.json','review.md']:
                require_valid(sha(root/sub/key)==sha(folder/sub/key),key+' drift')
        finish(len(report['rounds']))
        require_valid(read(root/'report.json')==report,'report drift')
    print('Verified independent review artifacts')

if __name__=='__main__':
    action,folder,*args=sys.argv[1:]
    root=Path(folder)
    import os
    workspace=Path(os.environ.get("BRM_WORKSPACE_ROOT",Path.cwd().parent)).resolve()
    if action=='snapshot':snapshot(*map(Path,args))
    elif action=='supplement':supplement(*map(Path,args))
    elif action=='freeze':freeze(Path(args[0]))
    elif action=='matrix':matrix(Path(args[0]))
    elif action=='finish':finish(int(args[0]))
    elif action=='verify':verify_run(root)
    elif action=='checkpoint':checkpoint(root,Path(args[0]))
    else:raise ValueError(action)
