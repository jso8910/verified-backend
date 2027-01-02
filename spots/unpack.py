"""unpack.py LOG: the archive in the log of spots/run.sh, without lines that other programs wrote into it."""
import base64, re, sys
t = open(sys.argv[1], encoding='latin1').read()
t = re.sub(r'flock: \d+: Bad file descriptor\n', '', t.split('=====BASE64\n')[1].split('=====END')[0])
sys.stdout.buffer.write(base64.b64decode(re.sub(r'\s', '', t), validate=True))
