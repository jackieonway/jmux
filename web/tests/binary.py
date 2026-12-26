"""从独立 HOME 启动单个二进制；不继承 PATH、代理或身份。"""
import hashlib, http.client, json, pathlib, re, shutil, socket, subprocess, sys, tempfile, time

root = pathlib.Path(__file__).resolve().parents[2]
assets = root / 'web/dist'
version = re.search(r'^version = "(.+)"', (root/'Cargo.toml').read_text(), re.M)[1]

def manifest():
    yield from json.loads((assets/'bundle.json').read_text())['files']

with tempfile.TemporaryDirectory(prefix='jmux-ui-bin-') as tmp:
    binary = shutil.copy(sys.argv[1], tmp)
    with socket.socket() as sock:
        sock.bind(('127.0.0.1',0)); port = sock.getsockname()[1]
    env = dict(HOME=tmp, PATH=tmp, HOST='127.0.0.1', SERVER_PORT=str(port), PUBLIC_ORIGIN='https://jmux.test', RP_ID='jmux.test', JMUX_READ_ONLY='1', TMUX_TMPDIR=tmp)
    with subprocess.Popen([binary,'start'],env=env,cwd=tmp,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL) as proc:
        try:
            def get(path):
                conn=http.client.HTTPConnection('127.0.0.1',port,timeout=3)
                conn.request('GET',path); r=conn.getresponse(); data=r.read(); conn.close()
                return r.status,r.getheader('content-type',''),data,r.getheader('location')
            for _ in range(100):
                assert proc.poll() is None
                try:
                    if get('/health')[0]==200: break
                except ConnectionRefusedError: time.sleep(.05)
            files=list(manifest())
            for file in files:
                status,mime,data,_=get(file['path'])
                assert (status,mime)==(200,file['mime']), (file['path'],status,mime)
                assert hashlib.sha256(data).hexdigest()==file['sha256'],file['path']
            assert get('/')==get('/index.html')
            start='/input-check/index.html'
            status,_,_,location=get(start)
            assert (status,location)==(200,None),(start,status,location)
            for url in ['/input-check','/input-check/']:
                status,_,_,location=get(url)
                assert (status,location)==(308,start),(url,status,location)
            for url in ['/api/unknown','/core/unknown','/assets/missing','/missing.js','/app.js','/input-check/missing']:
                status,mime,_,_=get(url); assert status==404 and 'html' not in mime,url
            print('candidate',len(files),'项静态资源及负例通过')
        finally: proc.terminate()
