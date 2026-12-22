"""Ground isolated search requests in seed files, never in a proposed plan."""
import re

# Support wire identifiers represented as byte arrays or packed hex strings.
BYTE_ARRAY = re.compile(r'(?:0x[0-9a-fA-F]{2}\s*,\s*){15,63}0x[0-9a-fA-F]{2}\b')
IDENTIFIER = re.compile(r'[a-zA-Z_][a-zA-Z_0-9]*|(?:0x)?[\da-fA-F]{32,128}\b')

def keys(text):
    for m in BYTE_ARRAY.finditer(text):
        yield ''.join(re.findall(r'0x(..)', m.group())).lower(), m.start()
    for m in IDENTIFIER.finditer(text):
        key = m.group().lower().removeprefix('0x').replace('_', '')
        if len(key) >= 8:
            yield key, m.start()

def discover(seed, requests, candidates):
    if not isinstance(requests, list) or len(requests) > 12:
        raise ValueError('expected at most 12 evidence requests')
    queries, rejected = {}, []
    for item in requests:
        if not isinstance(item, dict) or not all(isinstance(item.get(k),str) and
                0 < len(item[k]) <= 512 for k in ('path','symbol','reason')):
            raise ValueError('invalid evidence request')
        path, symbol = item['path'], item['symbol']
        body = seed.get(path, '')
        if not re.fullmatch(r'[a-zA-Z_0-9]{8,128}', symbol):
            rejected.append(symbol)
            continue
        key = symbol.lower().removeprefix('0x').replace('_','')
        pos = next((p for k,p in keys(body) if k == key), None)
        if pos is None:
            rejected.append(symbol)
            continue
        queries[key] = dict(symbol=symbol, path=path, line=body.count('\n',0,pos)+1,
                            reason=item['reason'], hits=[], omitted=0)
    selected = {}
    for repo, files in (candidates if queries else ()):
        matches = []
        for path, text in files.items():
            found = {}
            for key, pos in keys(text):
                if key in queries and key not in found:
                    found[key] = text.count('\n',0,pos)+1
            if found:
                wire = any(re.fullmatch('[a-f0-9]{32,128}', k) for k in found)
                test = bool(re.search(r'(^|[./_-])(tests?|fixtures?|mocks?)[./_-]',path))
                matches.append(((test, not wire, -max(map(len,found)), -len(found), path), found))
        for i, ((_,_,_,_,path), found) in enumerate(sorted(matches)):
            for key, line in found.items():
                if i >= 12:
                    queries[key]['omitted'] += 1
                else:
                    queries[key]['hits'].append(dict(path=path,line=line))
                    selected.setdefault(repo,set()).add(path.split('/',1)[1])
    return dict(requests=list(queries.values()), rejected=rejected,
                added={r:sorted(paths) for r,paths in selected.items()})


def verify_discovery(files, repos, requests, record):
    """Replay only the granted subset. Never reopen an old search catalog."""
    seed = set(record['seed'])
    added = record['added']
    if not seed or seed & added.keys() or seed | added.keys() != repos.keys():
        raise ValueError('discovery scope drift')
    for name, paths in added.items():
        if paths != repos[name]['paths']:
            raise ValueError('discovery path drift')
    original = {p:t for p,t in files.items() if p.split('/',1)[0] in seed}
    def granted():
        for name in sorted(added):
            yield name, {name+'/'+p:files[name+'/'+p] for p in added[name]}
    replay = discover(original, requests, granted())
    # Omitted counts cover files outside the frozen subset, protected by report hashes.
    checks = [dict(q, omitted=0) for q in record['requests']]
    if replay != dict(added=added, rejected=record['rejected'], requests=checks):
        raise ValueError('discovery evidence drift')
