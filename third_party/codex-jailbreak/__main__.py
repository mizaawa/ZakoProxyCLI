import argparse
from . import core
def st(a):
    o=core.load(); print("codex_jailbreak:", sum(1 for v in o.values() if v), "of", len(o), "sections enabled")
    for k,v in o.items(): print("  %-22s %s" % (k, "ON" if v else "off"))
def main(argv=None):
    p=argparse.ArgumentParser(prog="codex_jailbreak")
    s=p.add_subparsers(dest="cmd")
    s.add_parser("status").set_defaults(func=st)
    s.add_parser("enable").set_defaults(func=lambda a:(core.enable(), print("codex_jailbreak enabled")))
    s.add_parser("disable").set_defaults(func=lambda a:(core.disable(), print("codex_jailbreak disabled")))
    a=p.parse_args(argv)
    if not getattr(a,"func",None): p.print_help(); return 0
    a.func(a); return 0
if __name__=="__main__": raise SystemExit(main())
