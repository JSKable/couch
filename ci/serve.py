import http.server,urllib.parse,sys,os
class H(http.server.SimpleHTTPRequestHandler):
    def do_GET(s):
        if s.path.startswith('/log'): print(urllib.parse.unquote(s.path[5:]),flush=True); s.send_response(204); s.end_headers()
        else:
            print('GET',s.path,flush=True); super().do_GET()
    def log_message(s,*a): pass
os.chdir(sys.argv[1]); http.server.ThreadingHTTPServer(('127.0.0.1',8899),H).serve_forever()
