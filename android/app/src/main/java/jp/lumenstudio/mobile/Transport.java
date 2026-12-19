package jp.lumenstudio.mobile;


import android.annotation.SuppressLint;
import android.net.Uri;
import android.webkit.*;
import org.json.JSONObject;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.StandardOpenOption;
import java.util.*;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.RejectedExecutionException;
import java.util.concurrent.Semaphore;
import java.net.HttpURLConnection;

/** All executable assets are signed into the APK. No page content comes from the LAN. */
final class Transport extends WebViewClient {
    static final String ORIGIN="https://appassets.androidplatform.net";
    private static final String REPLY=ORIGIN+"/reply/";
    private static final String CSP="default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self'; "+
            "img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; font-src 'self'; "+
            "frame-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'; object-src 'none'";
    private final MainActivity app;
    private final WebView web;
    private volatile Server server;
    // An IP change on the same pinned PC must not discard the WebView's pending edits.
    void reconnect(Server target) {
        server=target;
        callback("LumenConnected","");
    }
    private final ThreadPoolExecutor tasks=new ThreadPoolExecutor(4,4,60,TimeUnit.SECONDS,new ArrayBlockingQueue<>(24));
    private final Semaphore thumbnailSlots=new Semaphore(4,true);
    private final ConcurrentHashMap<String,Reply> files=new ConcurrentHashMap<>();
    private final Set<HttpURLConnection> activity=ConcurrentHashMap.newKeySet();
    private volatile boolean stopped;

    @SuppressLint("SetJavaScriptEnabled")
    Transport(MainActivity app,WebView web,Server server) {
        this.app=app;this.web=web;this.server=server;
        WebSettings s=web.getSettings();
        s.setAllowFileAccess(false);s.setAllowContentAccess(false);
        s.setSaveFormData(false);
        s.setMixedContentMode(WebSettings.MIXED_CONTENT_NEVER_ALLOW);
        s.setCacheMode(WebSettings.LOAD_NO_CACHE);
        s.setDomStorageEnabled(true);s.setJavaScriptEnabled(true);
        s.setSupportMultipleWindows(false);
        s.setJavaScriptCanOpenWindowsAutomatically(false);
        s.setGeolocationEnabled(false);
        web.setWebViewClient(this);
        web.addJavascriptInterface(new Bridge(),"LumenAndroid");
    }
    void close(){
        stopped=true;tasks.shutdownNow();
        for(HttpURLConnection c:activity)c.disconnect();
        for(Reply r:files.values())r.remove();
        files.clear();
        web.removeJavascriptInterface("LumenAndroid");
    }
    static final class Reply {
        final File file; final String mime;
        Reply(File file,String mime){this.file=file;this.mime=mime;}
        void remove(){file.delete();}
    }
    private static String contentType(HttpURLConnection c){
        String raw=c.getContentType();
        if(raw!=null){
            String type=raw.split(";",2)[0].toLowerCase(Locale.ROOT).trim();
            if(type.matches("image/(jpeg|webp|png|tiff|avif|heic)|application/(json|zip)"))return type;
        }
        return "application/octet-stream";
    }
    private static WebResourceResponse response(int status,String type,InputStream in){
        HashMap<String,String> headers=new HashMap<>();
        headers.put("Content-Security-Policy",CSP);
        headers.put("X-Content-Type-Options","nosniff");
        headers.put("Referrer-Policy","no-referrer");
        headers.put("Cache-Control","no-store");
        return new WebResourceResponse(type,type.startsWith("text")||type.equals("application/json")?"utf-8":null,
                status,status<300?"OK":"Request failed",headers,in);
    }
    private static WebResourceResponse error(int code,String reason){
        byte[] data=("{\"detail\":"+JSONObject.quote(reason)+"}").getBytes(StandardCharsets.UTF_8);
        return response(code,"application/json",new ByteArrayInputStream(data));
    }
    private void done(HttpURLConnection c){activity.remove(c);c.disconnect();}
    private HttpURLConnection connect(String path,String method)throws Exception{
        HttpURLConnection c=server.open(Server.path(path),method);
        activity.add(c);
        if(stopped){done(c);throw new IOException();}
        return c;
    }
    private WebResourceResponse get(String path)throws Exception{
        if(path.startsWith("/api/thumb/"))return thumbnail(path);
        HttpURLConnection c=connect(path,"GET");
        try{
            InputStream body=Server.input(c);
            return response(c.getResponseCode(),contentType(c),new FilterInputStream(body){
                public void close() throws IOException{try{super.close();}finally{done(c);}}
            });
        }catch(Exception e){done(c);throw e;}
    }
    // WebView may defer consuming an intercepted response until the grid settles.
    // Finish each transfer here so scrolling cannot hold the PC's TLS slots open.
    // Render requests, their one-shot replies and other API calls bypass this gate.
    private WebResourceResponse thumbnail(String path)throws Exception{
        if(!thumbnailSlots.tryAcquire(5,TimeUnit.SECONDS))
            return error(503,"サムネイルの読み込みが混み合っています。");
        try{
            HttpURLConnection c=connect(path,"GET");
            try{
                c.setReadTimeout(20_000); // Let the viewport retry slow thumbnails.
                try(InputStream in=Server.input(c)){
                    return response(c.getResponseCode(),contentType(c),thumbnailBody(in,c.getContentLengthLong()));
                }
            }finally{done(c);}
        }finally{thumbnailSlots.release();}
    }
    private InputStream thumbnailBody(InputStream in,long length)throws IOException{
        if(length>=0 && length<=256*1024){
            byte[] bytes=new byte[(int)length];
            new DataInputStream(in).readFully(bytes);
            return new ByteArrayInputStream(bytes);
        }
        // Keep larger previews and chunked responses out of the Java heap.
        final long max=64L*1024*1024;
        if(length>max)throw new IOException();
        File file=app.temporaryFile();
        try{
            try(OutputStream out=new FileOutputStream(file)){
                long received=Server.copy(in,out,max);
                if(length>=0 && received!=length)throw new EOFException();
            }
            return Files.newInputStream(file.toPath(),StandardOpenOption.DELETE_ON_CLOSE);
        }finally{file.delete();}
    }
    private WebResourceResponse asset(String path) throws IOException {
        String name=path.equals("/")?"index.html":path.substring(8);
        if(!name.matches("[a-zA-Z0-9_-]+\\.[a-z]+"))throw new IOException();
        String type;
        switch(name.substring(name.lastIndexOf('.')+1)){
            case "html": type="text/html";break;
            case "css": type="text/css";break;
            case "js": type="application/javascript";break;
            case "svg": type="image/svg+xml";break;
            case "wasm": type="application/wasm";break;
            case "ttf": type="font/ttf";break;
            case "txt": type="text/plain";break;
            case "json": type="application/json";break;
            default: throw new IOException();
        }
        return response(200,type,app.getAssets().open("static/"+name));
    }
    @Override public boolean shouldOverrideUrlLoading(WebView view,WebResourceRequest request){
        return true;
    }
    @Override public WebResourceResponse shouldInterceptRequest(WebView view,WebResourceRequest request){
        Uri uri=request.getUrl();
        String path=uri.getEncodedPath();
        if(stopped||!"GET".equals(request.getMethod())||!uri.toString().startsWith(ORIGIN+"/")||path==null)
            return error(403,"許可されていないリクエストです。");
        try {
            if(path.equals("/"))return asset(path);
            if(request.isForMainFrame())return error(403,"ページを開けません。");
            if(path.startsWith("/static/"))return asset(path);
            if(path.startsWith("/api/"))return get(path+(uri.getEncodedQuery()==null?"":"?"+uri.getEncodedQuery()));
            if(path.startsWith("/reply/")){
                Reply part=files.remove(uri.toString());
                if(part!=null){
                    try{return response(200,part.mime,new FileInputStream(part.file));}
                    finally{part.remove();}
                }
            }
            return error(404,"データが見つかりません。");
        }catch(Exception e){return error(503,Server.message(e));}
    }
    private void submit(Runnable action){
        app.runOnUiThread(()->{if(!stopped&&!app.isDestroyed()&&app.transport==this)action.run();});
    }
    void callback(String function,String args){
        submit(()->web.evaluateJavascript("window."+function+"&&window."+function+"("+args+");",null));
    }
    private void answer(String id,int status,String url,String device,String error){
        callback("LumenReply",JSONObject.quote(id)+","+status+","+JSONObject.quote(url)+","+
                JSONObject.quote(device)+","+JSONObject.quote(error));
    }
    private void postData(String id,String path,String body){
        HttpURLConnection c=null;
        File file=null;
        try {
            c=connect(path,"POST");
            Server.jsonBody(c,body);
            file=app.temporaryFile();
            try(InputStream in=Server.input(c);FileOutputStream out=new FileOutputStream(file)){
                long count=Server.copy(in,out,Long.MAX_VALUE);
                if(c.getContentLengthLong()>=0&&count!=c.getContentLengthLong())throw new EOFException();
            }
            int status=c.getResponseCode();
            String device=c.getHeaderField("x-lumen-device");
            String url=REPLY+UUID.randomUUID();
            if(stopped)return;
            Reply result=new Reply(file,contentType(c));
            files.put(url,result);file=null;
            if(stopped){files.remove(url);result.remove();return;}
            web.postDelayed(()->{if(files.remove(url,result))result.remove();},120000);
            answer(id,status,url,device==null?"":device,"");
        }catch(Exception e){answer(id,0,"","",Server.message(e));}
        finally{if(c!=null)done(c);if(file!=null)file.delete();}
    }

    // Every picker requires an explicit user selection through the Android SAF.
    final class Bridge {
        @JavascriptInterface public void post(String id,String path,String json){
            if(id==null||id.length()>128||stopped)return;
            if(json==null||json.length()>24*1024*1024){answer(id,0,"","","リクエストが大きすぎます。");return;}
            try{tasks.execute(()->postData(id,path,json));}
            catch(RejectedExecutionException e){answer(id,0,"","","処理中です。少し待って再試行してください。");}
        }
        @JavascriptInterface public void save(String url,String name){
            submit(()->app.save(files.remove(url),name));
        }
        @JavascriptInterface public void saveText(String name,String text){
            submit(()->app.saveText(name,text));
        }
        @JavascriptInterface public void pick(){submit(()->app.pick(false));}
        @JavascriptInterface public void recoverRaw(String id){submit(()->app.recoverRaw(id));}
        @JavascriptInterface public void loadRecipe(){submit(()->app.pick(true));}
        @JavascriptInterface public void settings(){submit(app::settings);}
        @JavascriptInterface public void exit(){submit(()->app.moveTaskToBack(true));}
        /** Switch to developing on this phone with the bundled engine (no PC). */
        @JavascriptInterface public void useLocal(){submit(()->app.startLocal(""));}
        /** "local" when this phone develops by itself, "pc" when paired with a PC. */
        @JavascriptInterface public String mode(){Server s=server;return s!=null&&s.local?"local":"pc";}
    }
}
