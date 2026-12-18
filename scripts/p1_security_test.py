#!/usr/bin/env python3
"""Phase 6C adversarial checks. Expects fresh test-mode API with bootstrap
super admin (TEST_ADMIN_EMAIL/PASSWORD) + TETHERLAB_TEST_RESET_DELIVERY=1.
No secret values printed."""
import json,os,sys,time,urllib.request,urllib.error,uuid
BASE=os.environ.get("API_BASE","http://127.0.0.1:8799"); passed=failed=0
def call(m,path,body=None,token=None,headers=None):
    data=json.dumps(body).encode() if body is not None else None
    req=urllib.request.Request(BASE+path,data=data,method=m); req.add_header("content-type","application/json")
    if token: req.add_header("authorization",f"Bearer {token}")
    for k,v in (headers or {}).items(): req.add_header(k,v)
    try:
        with urllib.request.urlopen(req,timeout=10) as r: return r.status,json.loads(r.read() or b"{}"),r.headers
    except urllib.error.HTTPError as e:
        try: return e.code,json.loads(e.read() or b"{}"),e.headers
        except Exception: return e.code,{},e.headers
def check(n,c,d=""):
    global passed,failed
    print(("PASS " if c else "FAIL ")+n+(f" {d}" if not c else "")); passed+=bool(c); failed+=not c
def reg(pw="P1-Test-Pass-1"):
    e=f"p1-{uuid.uuid4().hex[:8]}@example.com"; s,r,_=call("POST","/auth/register",{"full_name":"P1 Tester","email":e,"password":pw,"client_type":"native"}); return e,s,r
# session lifecycle + reuse
email,s,r=reg(); check("register session",s==200 and r.get("refresh_token") and r.get("expires_in")==900,str(s))
tok,ref=r["token"],r["refresh_token"]
s,r2,_=call("POST","/auth/refresh",{"refresh_token":ref}); check("refresh rotates",s==200 and r2.get("refresh_token") not in (None,ref),str(s))
s,_,_=call("POST","/auth/refresh",{"refresh_token":ref}); check("immediate reuse grace conflict",s==409,str(s))
check("grace keeps session",call("GET","/auth/me",token=r2["token"])[0]==200)
time.sleep(11)
s,_,_=call("POST","/auth/refresh",{"refresh_token":ref}); check("reuse after grace rejected",s==401,str(s))
s,_,_=call("GET","/auth/me",token=r2["token"]); check("reuse revokes session access",s==401,str(s))
# logout
s,r,_=call("POST","/auth/login",{"email":email,"password":"P1-Test-Pass-1","client_type":"native"})
tok,ref=r["token"],r["refresh_token"]; s,_,_=call("POST","/auth/logout",{"refresh_token":ref},token=tok); check("logout",s==200,str(s))
check("logged-out access rejected",call("GET","/auth/me",token=tok)[0]==401)
check("logged-out refresh rejected",call("POST","/auth/refresh",{"refresh_token":ref})[0]==401)
check("repeat logout safe",call("POST","/auth/logout",{"refresh_token":ref})[0]==200)
# browser cookie
s,r,h=call("POST","/auth/login",{"email":email,"password":"P1-Test-Pass-1","client_type":"browser"})
cookie=h.get("Set-Cookie",""); check("browser cookie httponly no body refresh",s==200 and "HttpOnly" in cookie and "refresh_token" not in r,cookie.split(";")[0][:40])
ck=cookie.split(";")[0]
check("cookie refresh needs csrf",call("POST","/auth/refresh",{},headers={"Cookie":ck})[0] in (400,401,403))
s,r,h=call("POST","/auth/refresh",{},headers={"Cookie":ck,"x-tetherlab-csrf":"1","Origin":"http://localhost:5173"})
check("cookie refresh rotates",s==200 and "HttpOnly" in h.get("Set-Cookie",""),str(s))
# enumeration + reset
s1,a,_=call("POST","/auth/forgot-password",{"email":email}); s2,b,_=call("POST","/auth/forgot-password",{"email":"nobody-"+uuid.uuid4().hex+"@example.com"})
check("forgot generic identical",s1==s2==200 and a.get("message")==b.get("message"))
rt=a.get("reset_token"); check("test reset token delivered only test mode",bool(rt))
s,_,_=call("POST","/auth/reset-password",{"token":rt,"new_password":"P1-Reset-Pass-2"}); check("reset succeeds",s==200,str(s))
check("reset reuse rejected",call("POST","/auth/reset-password",{"token":rt,"new_password":"P1-Reset-Pass-3"})[0]==400)
check("old password fails",call("POST","/auth/login",{"email":email,"password":"P1-Test-Pass-1"})[0]==401)
s,r,_=call("POST","/auth/login",{"email":email,"password":"P1-Reset-Pass-2","client_type":"native"}); check("new password works",s==200,str(s))
tok,ref=r["token"],r["refresh_token"]
# password change revokes
s,_,_=call("POST","/auth/change-password",{"current_password":"P1-Reset-Pass-2","new_password":"P1-Changed-3"},token=tok); check("change password",s==200,str(s))
check("pre-change access revoked",call("GET","/auth/me",token=tok)[0]==401)
check("pre-change refresh revoked",call("POST","/auth/refresh",{"refresh_token":ref})[0]==401)
# SSE query token
s,r,_=call("POST","/auth/login",{"email":email,"password":"P1-Changed-3","client_type":"native"}); tok=r["token"]
check("sse query token rejected",call("GET",f"/events?token={tok}")[0]==401)
check("sse unauth rejected",call("GET","/events")[0]==401)
# RBAC with bootstrap super + promoted admin
ae,ap=os.environ.get("TEST_ADMIN_EMAIL"),os.environ.get("TEST_ADMIN_PASSWORD")
if ae and ap:
    s,sup,_=call("POST","/auth/login",{"email":ae,"password":ap,"client_type":"native"}); check("super login",s==200,str(s)); stok=sup["token"]
    e2,s2,r2=reg(); uid=r2["user"]["id"]
    s,_,_=call("PATCH",f"/admin/users/{uid}",{"role":"admin"},token=stok); check("super grants admin",s==200,str(s))
    s,adm,_=call("POST","/auth/login",{"email":e2,"password":"P1-Test-Pass-1","client_type":"native"}); atok=adm["token"]
    check("admin cannot grant super",call("PATCH",f"/admin/users/{uid}",{"role":"super_admin"},token=atok)[0]==403)
    check("admin cannot settings patch",call("PATCH","/admin/settings",{"maintenance_mode":True},token=atok)[0]==403)
    check("admin cannot credit adjust",call("POST","/admin/credits/adjust",{"user_id":uid,"amount":10,"reason":"x"},token=atok)[0]==403)
    # PATCH no-mutate: invalid product patch
    s,prods,_=call("GET","/admin/products?page_size=1",token=stok); prod=prods["items"][0]
    s,_,_=call("PATCH",f"/admin/products/{prod['id']}",{"demo_credit_cost":-5,"name":"HACKED"},token=atok); check("negative cost rejected",s==400,str(s))
    s,prods,_=call("GET","/admin/products?page_size=50",token=stok); cur=[p for p in prods["items"] if p["id"]==prod["id"]][0]
    check("invalid patch zero mutation",cur["name"]==prod["name"] and cur["demo_credit_cost"]==prod["demo_credit_cost"])
    # role change revokes target session
    check("admin session works before demotion",call("GET","/auth/me",token=atok)[0]==200)
    s,_,_=call("PATCH",f"/admin/users/{uid}",{"role":"user"},token=stok); check("super demotes",s==200,str(s))
    check("demotion revokes session",call("GET","/auth/me",token=atok)[0]==401)
else:
    check("admin env provided",False,"TEST_ADMIN_* missing")
# rate limit login (fresh account identifier)
e3=f"rate-{uuid.uuid4().hex[:8]}@example.com"; codes=[call("POST","/auth/login",{"email":e3,"password":"Wrong-Pass-1"})[0] for _ in range(12)]
check("login rate limited",429 in codes,str(codes))
print(f"TOTAL {passed} passed {failed} failed"); sys.exit(1 if failed else 0)
