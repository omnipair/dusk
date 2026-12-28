"""Negative controls. Exercise the recorded evidence without rewriting any files."""
import re
import unittest

from reconcile import WORK, check_cash, classify_curve, schedule, select


def change(text, tag, column):
    pattern = rf'^FV {tag} ([0-9 -]+)$'
    def altered(m):
        data = m[1].split()
        data[column] = str(int(data[column]) + 1)
        return f'FV {tag} ' + ' '.join(data)
    result, edits = re.subn(pattern, altered, text, flags=re.M)
    assert edits
    return result


class Controls(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.calls = select()

    def case(self, seed, suite, line):
        raw = (WORK / f'seed{seed}/trace.log').read_text(encoding='utf-8')
        (trial,) = re.findall(rf'FV BEGIN {suite}:{line}\n(.*?)FV END',raw,re.S)
        main = re.sub(r'FV ALTBEGIN .*?FV ALTEND\n','',trial,flags=re.S)
        args = list(map(int,self.calls[seed,suite,line].split(' = ')[0].split()[1:]))
        return raw,trial,main,args

    def test_inventory_and_mark(self):
        _,trial,main,args = self.case(2,'positions',133)
        self.assertEqual(classify_curve(main,trial,args)[0], 'stale offset')
        for tag,col in [('START',1),('SHIFT',4),('BASIS',8)]:
            with self.subTest(tag=tag), self.assertRaises(AssertionError):
                classify_curve(change(main,tag,col),trial,args)
        for tag,col in [('ALTOK',6),('ALTOK',11),('ALTOK',15),('PROBES',1)]:
            with self.subTest(tag=tag,col=col), self.assertRaises(AssertionError):
                classify_curve(main,change(trial,tag,col),args)

    def test_rebuild(self):
        for seed,line,tag,col in [(2,6824,'EQUITY',5),(3,7466,'FROZEN',7),(1,6607,'BOOK',3)]:
            _,trial,main,args = self.case(seed,'positions',line)
            classify_curve(main,trial,args)
            with self.subTest(tag=tag), self.assertRaises(AssertionError):
                classify_curve(change(main,tag,col),trial,args)

    def test_cash(self):
        _,_,main,args = self.case(1,'terminal',1182)
        check_cash(main,args)
        for tag,col in [('PRINCIPAL',6),('CASH',1),('ALTCASH',2),('ALTCASH',5),('ALTCASH',12)]:
            with self.subTest(tag=tag,col=col), self.assertRaises(AssertionError):
                check_cash(change(main,tag,col),args)

    def test_quoted_terms(self):
        raw,_,_,args = self.case(3,'positions',8906)
        schedule(raw,'positions',8906,args,'curve sale')
        with self.assertRaises(AssertionError):
            schedule(change(raw,'SCHEDULE positions 8906',2),'positions',8906,args,'curve sale')
        raw,_,_,args = self.case(3,'terminal',28109)
        schedule(raw,'terminal',28109,args,'external recovery')
        with self.assertRaises(AssertionError):
            schedule(raw.replace('PositionNotLiquidatable','Other'),'terminal',28109,args,'external recovery')


if __name__ == '__main__':
    unittest.main()
