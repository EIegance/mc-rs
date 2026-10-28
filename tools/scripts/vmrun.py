import sys
import os; sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import remote
vm = remote.DEFAULT_VM
args = sys.argv[1:]
if args and args[0] in remote.VMS:
    vm, args = args[0], args[1:]
rc, out, err = remote.ssh(vm, " ".join(args), check=False)
sys.stdout.buffer.write(out)
sys.stderr.buffer.write(err)
sys.exit(rc)
