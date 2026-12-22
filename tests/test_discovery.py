"""Scope, grounding and bounded discovery without network or model calls."""
import runpy
import unittest
from pathlib import Path

module = runpy.run_path(str(Path(__file__).resolve().parents[1]/'src/discovery.py'))
discover = module['discover']
verify_discovery = module['verify_discovery']


class Discovery(unittest.TestCase):
    seed = {'seed/a.rs':'// x\nfn reserve_ticket() {}\n'}
    request = dict(path='seed/a.rs', symbol='reserve_ticket', reason='find caller')

    def test_grounded_and_exact(self):
        files = {'app/a.ts':'// test\nreserveTicket()', 'app/other.ts':'reserveTicketExtra()'}
        r = discover(self.seed, [self.request], [('app',files)])
        self.assertEqual(r['added'], {'app':['a.ts']})
        self.assertEqual(r['requests'][0]['line'], 2)
        self.assertEqual(r['requests'][0]['hits'], [{'path':'app/a.ts','line':2}])

    def test_invalid_anchors_never_search(self):
        def forbidden():
            raise AssertionError('read outside the seed')
            yield
        for req in [dict(self.request,path='../x'),dict(self.request,symbol='guess_field'),
                    dict(self.request,symbol='.*'),dict(self.request,symbol='ticket')]:
            self.assertFalse(discover(self.seed,[req],forbidden())['added'])

    def test_replay_and_tamper(self):
        files = {'app/a.ts':'reserveTicket()'}
        record = discover(self.seed,[self.request],[('app',files)])
        record['seed'] = ['seed']
        repos = {'seed':{},'app':{'paths':['a.ts']}}
        verify_discovery({**self.seed,**files},repos,[self.request],record)
        record['requests'][0]['hits'][0]['line'] = 100
        with self.assertRaises(ValueError):
            verify_discovery({**self.seed,**files},repos,[self.request],record)

    def test_wire_formats(self):
        key = bytes(range(32)).hex()
        body = ',\n'.join(f'0x{i:02x}' for i in range(32))
        result = discover({'seed/a.rs':body},[dict(self.request,symbol=key)],
                          [('reader',{'reader/a.rs':f'"0x{key}"'})])
        self.assertEqual(result['added'],{'reader':['a.rs']})

    def test_hidden_callers_and_controls(self):
        event = bytes(range(32)).hex()
        source = {'seed/a.rs': 'fn reserve_ticket() {}\n' + event}
        queries = [self.request, dict(self.request, symbol=event)]
        caller = ('client', {'client/c.ts': 'reserveTicket()'})
        consumer = ('read', {'read/r.rs': f'const EVENT: &str = "{event}";'})
        control = ('control', {'control/log.rs': 'fn cancel_ticket() {}'})
        for allowed, expected in [
            ([control], set()),
            ([control, consumer], {'read'}),
            ([caller, consumer, control], {'client', 'read'}),
        ]:
            with self.subTest(authorized=[k for k, _ in allowed]):
                self.assertEqual(set(discover(source, queries, allowed)['added']), expected)

    def test_budget_and_missing(self):
        files = {f'app/{i}.ts':'reserveTicket()' for i in range(14)}
        result = discover(self.seed,[self.request],[('app',files)])
        self.assertEqual(len(result['added']['app']),12)
        self.assertEqual(result['requests'][0]['omitted'],2)
        result = discover(self.seed,[self.request],[])
        self.assertEqual(result['requests'][0]['hits'],[])
        with self.assertRaises(ValueError):
            discover(self.seed,[self.request]*13,[])
