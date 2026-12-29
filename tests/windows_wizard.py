"""使用专属临时目录、测试证书与本机 HTTPS 入口。严禁打印配对数据或采集配对页。"""
from windows_tray import *
import base64
import shutil
import http.client
import http.server
import ssl
import threading
import json

def fill(h,id,value):
    buf=c.create_unicode_buffer(value)
    assert user.SendMessageW(user.GetDlgItem(h,id),12,0,c.addressof(buf))

class Fixture(http.server.BaseHTTPRequestHandler):
    """测试版 Axum 内存传输。绑定本机，每次只代理一条隔离 HTTP 请求。"""
    def log_message(self,*args):
        pass

    def do_GET(self):
        packet=self.raw_requestline
        if self.path in ("/ws","/shell") and self.headers.get("cookie"):
            self.close_connection=True
            return
        for name,value in self.headers.items():
            if name.lower()!="connection":
                packet+=(name+": "+value+"\r\n").encode("latin-1")
        close=b"close, Upgrade" if self.headers.get("Upgrade") else b"close"
        packet+=b"Connection: "+close+b"\r\n\r\n"
        packet+=self.rfile.read(int(self.headers.get("Content-Length",0)))
        with self.server.lock:
            child=self.server.child
            child.stdin.write(base64.b64encode(packet)+b"\n")
            child.stdin.flush()
            reply=child.stdout.readline()
            while reply and not reply.startswith(b"REPLY "):
                reply=child.stdout.readline()
            if reply:
                self.wfile.write(base64.b64decode(reply[6:]))
        self.close_connection=True
    do_POST=do_GET


class Proxy(http.server.BaseHTTPRequestHandler):
    def log_message(self,*args):
        pass

    def do_GET(self):
        if self.path in ("/health","/ws","/shell"):
            self.server.calls.add(self.path)
        body=self.rfile.read(int(self.headers.get("Content-Length",0)))
        conn=http.client.HTTPConnection("127.0.0.1",self.server.local,timeout=5)
        try:
            headers={k:v for k,v in self.headers.items() if k.lower() not in ("accept-encoding","connection")}
            headers["X-Forwarded-Proto"]="https"
            headers["Connection"]="Upgrade" if self.headers.get("Upgrade") else "close"
            conn.request(self.command,self.path,body,headers)
            r=conn.getresponse()
            data=r.read()
            status=r.status
            if self.path=="/health":
                failure=self.server.fail
                if failure in (403,421,502):
                    # 保留正确的 JMux 正文，确保非成功状态不会被误判为健康。
                    status=failure
                elif failure=="product":
                    data=json.dumps({**json.loads(data),"product":"other"}).encode()
                elif failure=="boot":
                    data=json.dumps({**json.loads(data),"bootId":"other"}).encode()
            if self.path==self.server.fail:
                status=400
            self.send_response(status)
            for key,value in r.getheaders():
                if key.lower() in ("content-type","set-cookie","location","cache-control"):
                    self.send_header(key,value)
            self.send_header("Content-Length",str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        except (ConnectionError,OSError):
            self.close_connection=True
        finally:
            conn.close()

    do_POST=do_GET

def virtual_pair(origin,code):
    p=subprocess.run(["node.exe",str(Path(__file__).with_name("windows_pair.cjs"))],
                     input=json.dumps([origin,code]),text=True,capture_output=True,timeout=40)
    assert p.returncode==0, "虚拟设备未通过注册"

def run(binary,tmp,certs):
    env=env_for(tmp)
    env["JMUX_PROXY_CA_FILE"]=str(certs/"ca.pem")
    data=Path(tmp)/"JMux"/"data"
    port=free_port()
    proxy=http.server.ThreadingHTTPServer(("127.0.0.1",0),Proxy)
    proxy.local=int(port)
    proxy.fail=None
    proxy.calls=set()
    ctx=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.load_cert_chain(certs/"server.pem",certs/"server.key")
    server_names=[]
    ctx.set_servername_callback(lambda sock,name,context: server_names.append(name))
    proxy.socket=ctx.wrap_socket(proxy.socket,server_side=True)
    thread=threading.Thread(target=proxy.serve_forever,daemon=True)
    thread.start()
    origin="https://localhost:"+str(proxy.server_port)
    proc=start(binary,env,"tray","--native")
    h=None
    local=None
    reserved=None
    try:
        h=wait(lambda:windows(proc.pid))[0]
        wait(lambda:user.GetDlgItem(h,202))
        fill(h,202,origin)
        wait(lambda:text(h,203)=="localhost")
        fill(h,204,port)
        assert not user.GetDlgItem(h,206)
        wait(lambda:"控制端点" in text(h,205))
        capture(h,"wizard")
        with socket.socket() as sock:
            sock.bind(("127.0.0.1",int(port)))
            sock.listen()
            invoke(h,201)
            wait(lambda:"占用" in text(h,112))
            assert not (data/"jmux.env").exists()
        # 核验原子保存失败不会留下新配置。
        subprocess.run([binary,"setup","--no-service","--origin",origin,"--rp-id","localhost",
                        "--port",port,"--workspace",tmp],env=env,cwd=tmp,check=True,capture_output=True)
        (data/"jmux.env").unlink()
        invalid=data/"jmux.db"
        invalid.write_bytes(b"invalid-sqlite-header"*16)
        invoke(h,201)
        wait(lambda:"回退" in text(h,112))
        assert not (data/"jmux.env").exists()
        invalid.unlink()
        key=c.create_unicode_buffer(256)
        user.GetClassNameW(w.HWND(h),key,len(key))
        invoke(h,201)
        assert proc.wait(15)==0
        user.FindWindowW.restype=w.HWND
        h=wait(lambda:user.FindWindowW(key,None))
        wait(lambda:port in text(h,105))
        saved=(data/"jmux.env").read_text(encoding="utf8").splitlines()
        assert "PUBLIC_ORIGIN="+origin in saved and "SERVER_PORT="+port in saved
        assert not any(line.startswith(("JMUX_WORKSPACE_","JMUX_CODEX_REMOTE_")) for line in saved)
        print("首次向导、RP ID、端口冲突、保存失败回退及自动重启通过",flush=True)
        if len(sys.argv)>3:
            invoke(h,102)
            wait(lambda:not user.IsWindow(w.HWND(h)))
            ca=Path(tmp)/"fixture.pem"
            shutil.copyfile(certs/"ca.pem",ca)
            env.update(JMUX_WIZARD_FIXTURE="1",JMUX_PROXY_CA_FILE=str(ca),JMUX_ORIGIN_IP="127.0.0.1")
            # 配置的端口没有本机 HTTP 服务。仅测试代理可经独立桥接端口访问
            # 托盘进程的 Axum 内存监听器，校验必须直接使用运行中实例的 bootId。
            reserved=socket.socket()
            reserved.bind(("127.0.0.1",int(port)))
            local=http.server.ThreadingHTTPServer(("127.0.0.1",0),Fixture)
            proxy.local=local.server_port
            assert proxy.local!=int(port)
            local.lock=threading.Lock()
            proc=subprocess.Popen([str(Path(sys.argv[3]).resolve()),"--ignored","--exact",
                "tests::windows_shell_test::tray_fixture","--test-threads=1","--nocapture"],
                env=env,cwd=tmp,stdin=subprocess.PIPE,stdout=subprocess.PIPE)
            local.child=proc
            threading.Thread(target=local.serve_forever,daemon=True).start()
            h=wait(lambda:windows(proc.pid))[0]
            wait(lambda:"运行" in text(h,105))
            shutil.copyfile(certs/"server.pem",ca)
            invoke(h,110)
            wait(lambda:"失败" in text(h,112))
            assert not user.GetDlgItem(h,302)
            shutil.copyfile(certs/"ca.pem",ca)
        if not local:
            try:
                conn=http.client.HTTPConnection("127.0.0.1",int(port),timeout=3)
                conn.request("GET","/health")
                print("本机回环状态",conn.getresponse().status,flush=True)
                conn.close()
            except OSError as err:
                print("本机回环异常",type(err).__name__,flush=True)
        for failure,reason in ((403,"403"),(421,"421"),(502,"502"),("product","JMux"),
                               ("boot","启动标识"),("/ws","/ws"),("/shell","/shell")):
            proxy.calls.clear()
            proxy.fail=failure
            invoke(h,110)
            endpoint=failure if failure in ("/ws","/shell") else "/health"
            wait(lambda:endpoint in proxy.calls and "失败" in (note:=text(h,112)) and reason in note,26)
            assert not user.GetDlgItem(h,302)
            print("代理检查",failure,sorted(proxy.calls),flush=True)
            if endpoint=="/health":
                assert proxy.calls=={"/health"}
        proxy.calls.clear()
        server_names.clear()
        proxy.fail=None
        invoke(h,110)
        wait(lambda:user.GetDlgItem(h,302),26)
        assert proxy.calls=={"/health","/ws","/shell"}
        assert server_names and set(server_names)=={"localhost"}
        if local:
            print("配置端口无本机监听，HTTPS 已核对托盘启动标识和两个 Upgrade",flush=True)
        first=text(h,302)
        assert len(first)>32
        invoke(h,111)
        wait(lambda: not user.GetDlgItem(h,302))
        invoke(h,110)
        wait(lambda:user.GetDlgItem(h,302),26)
        assert text(h,302)!=first
        first=text(h,302)
        invoke(h,110)
        wait(lambda:bool(text(h,302)) and text(h,302)!=first,26)
        assert user.PostMessageW(h,0x2b1,7,0)
        wait(lambda:not user.GetDlgItem(h,302))
        invoke(h,110)
        wait(lambda:user.GetDlgItem(h,302),26)
        virtual_pair(origin,text(h,302))
        wait(lambda:"已绑定" in text(h,112))
        print("不同启动标识、两个 Upgrade、刷新与锁屏、虚拟通行密钥注册通过",flush=True)
    finally:
        if h and user.IsWindow(w.HWND(h)):
            invoke(h,102)
            wait(lambda:not user.IsWindow(w.HWND(h)))
        if local:
            local.shutdown()
            local.server_close()
            proc.stdin.close()
        if reserved:
            reserved.close()
        if proc.poll() is None:
            proc.wait(10)
        assert proc.returncode==0
        proxy.shutdown()
        proxy.server_close()
        thread.join(5)

if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="jmux-wizard-") as tmp:
        run(str(Path(sys.argv[1]).resolve()),tmp,Path(sys.argv[2]).resolve())
