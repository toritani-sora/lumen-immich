package jp.lumenstudio.mobile;


import android.content.Context;
import android.content.SharedPreferences;
import android.os.Build;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.Base64;
import org.json.JSONObject;
import java.io.*;
import java.net.*;
import java.nio.charset.StandardCharsets;
import java.security.*;
import java.security.cert.CertificateException;
import java.security.cert.X509Certificate;
import java.util.Locale;
import java.util.UUID;
import javax.crypto.*;
import javax.crypto.spec.GCMParameterSpec;
import javax.net.ssl.*;

/** Native transport. The WebView never receives the invitation, pin, or bearer token. */
final class Server {
    static final String PREFIX = "lumen://pair#v1~";
    static final long MAX_UPLOAD=512L*1024*1024;
    static final String SIZE_ERROR="512 MiB 以下のファイルを選択してください。";
    private static final String KEY = "lumen.mobile.v1";
    final String host, fingerprint;
    final int port;
    /** True for the engine started inside this app. It has no TLS and no pairing. */
    final boolean local;
    private final String token, localToken;
    private final SSLSocketFactory tls;
    private final HostnameVerifier verifier;

    static final class Invite {
        final Server address;
        private final String code;
        Invite(String input) throws Exception {
            String link = input.trim();
            if (!link.startsWith(PREFIX) || link.length() > 200) throw invalid();
            String[] p = link.substring(PREFIX.length()).split("~", -1);
            if (p.length!=4 || !p[3].matches("[0-9a-f]{32}")) throw invalid();
            address = new Server(p[0], p[1], p[2], "");
            code = p[3];
        }
        Server pair() throws Exception {
            String model = Build.MODEL.trim();
            JSONObject request = new JSONObject().put("code",code)
                    .put("name",model.isEmpty()?"Android":model.substring(0,Math.min(32,model.length())));
            JSONObject result=address.requestJson("pair", request);
            String granted=result.getString("token");
            if (!granted.matches("[0-9a-f]{64}")) throw invalid();
            return new Server(address.host,String.valueOf(address.port),address.fingerprint,granted);
        }
    }
    private static IllegalArgumentException invalid() {
        return new IllegalArgumentException("招待リンクを確認してください。");
    }
    private static boolean allowedAddress(String ip) {
        String[] p=ip.split("\\.",-1);
        if (p.length!=4) return false;
        for (String part:p) {
            if (!part.matches("0|[1-9][0-9]{0,2}") || Integer.parseInt(part)>255) return false;
        }
        int a=Integer.parseInt(p[0]), b=Integer.parseInt(p[1]);
        // https://tailscale.com/docs/reference/reserved-ip-addresses
        if(a==100){
            int c=Integer.parseInt(p[2]);
            if(b==100 && (c==0 || c==100))return false;
            if(b==115 && (c==92 || c==93))return false;
            return b>=64 && b<=127 && !ip.equals("100.101.102.103");
        }
        return a==10 || a==172 && b>=16 && b<=31 || a==192 && b==168 || ip.equals("127.0.0.1");
    }
    // The PC's self-signed leaf is enrolled out of band by the user.
    // Validate its exact DER fingerprint before allowing any HTTP credentials.
    @android.annotation.SuppressLint("CustomX509TrustManager")
    private Server(String host,String service,String pin,String token) throws Exception {
        if (!allowedAddress(host)||!service.matches("[1-9][0-9]{3,4}")||
                !pin.matches("[0-9a-f]{64}")||(!token.isEmpty()&&!token.matches("[0-9a-f]{64}"))) throw invalid();
        this.host=host;
        this.port=Integer.parseInt(service);
        if (port<1024 || port>65535) throw invalid();
        this.fingerprint=pin;
        this.token=token;
        this.local=false;
        this.localToken="";
        // Keep a stable TLS identity for pooling across requests to the same pinned PC.
        verifier=(name,session)->{
            try{return name.equals(this.host)&&matches(session.getPeerCertificates()[0]);}
            catch(SSLPeerUnverifiedException|RuntimeException e){return false;}
        };
        SSLContext context=SSLContext.getInstance("TLS");
        context.init(null,new TrustManager[]{new X509TrustManager(){
            public X509Certificate[] getAcceptedIssuers(){return new X509Certificate[0];}
            public void checkClientTrusted(X509Certificate[] chain,String algorithm) throws CertificateException {
                throw new CertificateException();
            }
            public void checkServerTrusted(X509Certificate[] chain,String algorithm) throws CertificateException {
                if (chain==null||chain.length==0||chain[0]==null||!matches(chain[0]))
                    throw new CertificateException("証明書がペアリング時と異なります。");
                chain[0].checkValidity();
            }
        }},null);
        tls=context.getSocketFactory();
    }
    private boolean matches(java.security.cert.Certificate cert) {
        try {
            byte[] sha=MessageDigest.getInstance("SHA-256").digest(cert.getEncoded());
            StringBuilder hex=new StringBuilder();
            for (byte b:sha) hex.append(String.format(Locale.ROOT,"%02x",b&255));
            return fingerprint.contentEquals(hex);
        } catch (GeneralSecurityException e) { return false; }
    }
    // The in-app engine listens on loopback only and accepts a per-launch secret.
    private Server(int localPort,String secret){
        host="127.0.0.1";port=localPort;fingerprint="";token="";
        local=true;localToken=secret;tls=null;verifier=null;
    }
    static Server local(int port,String secret){return new Server(port,secret);}
    String endpoint(){return local?"このスマホ":host+":"+port;}
    Server relocate(String input) throws Exception {
        String[] parts=input.trim().split(":",-1);
        if (parts.length!=2) throw new IllegalArgumentException();
        return new Server(parts[0],parts[1],fingerprint,token);
    }
    static String path(String supplied) {
        if(supplied==null||supplied.length()>16000) throw invalid();
        String p=supplied.startsWith("/api/")?supplied.substring(5):supplied;
        String name=p.split("\\?",2)[0];
        if(!name.matches("[a-z]+(/[a-zA-Z0-9-]+)?")||p.contains("#")||p.contains("\\")||
                p.contains("\r")||p.contains("\n")||p.contains("\0")) throw invalid();
        String first=name.split("/",2)[0];
        switch(first){
            case "status":case "photos":case "photo":case "ping":case "albums":case "tags":
            case "inspect":case "thumb":case "presets":case "paste":case "render":
            case "save":case "stop":case "sync":case "auto":case "favorite":case "export":
            case "merge":case "import":
            // Immich settings are refused by the PC's phone endpoint and used only by the in-app engine.
            case "connect":case "disconnect":return p;
            case "cache":if (name.equals("cache")) return p; throw invalid();
            default:throw invalid();
        }
    }
    HttpURLConnection open(String path, String method) throws Exception {
        if(local){
            HttpURLConnection c=(HttpURLConnection)new URL("http",host,port,"/api/"+path).openConnection(Proxy.NO_PROXY);
            c.setInstanceFollowRedirects(false);
            c.setConnectTimeout(4000);
            c.setReadTimeout(path.equals("status")?15000:1_200_000);
            c.setUseCaches(false);
            c.setRequestMethod(method);
            c.setRequestProperty("X-Lumen","1");
            c.setRequestProperty("X-Lumen-Token",localToken);
            c.setRequestProperty("Accept-Encoding","identity");
            return c;
        }
        URL url=new URL("https",host,port,"/api/"+path);
        HttpsURLConnection c=(HttpsURLConnection)url.openConnection(Proxy.NO_PROXY);
        c.setSSLSocketFactory(tls);
        c.setHostnameVerifier(verifier);
        c.setInstanceFollowRedirects(false);
        c.setConnectTimeout(8000);
        c.setReadTimeout(path.equals("pair")||path.equals("status")||path.equals("unpair")?15000:1_200_000);
        c.setUseCaches(false);
        c.setRequestMethod(method);
        c.setRequestProperty("X-Lumen","1");
        c.setRequestProperty("Accept-Encoding","identity");
        if(!token.isEmpty()) c.setRequestProperty("Authorization","Bearer "+token);
        return c;
    }
    static InputStream input(HttpURLConnection c) throws IOException {
        int status=c.getResponseCode();
        if(status>=300&&status<400)throw new IOException("転送先は利用できません。");
        InputStream in=status>=400?c.getErrorStream():c.getInputStream();
        return in!=null?in:new ByteArrayInputStream(new byte[0]);
    }
    static void jsonBody(HttpURLConnection c,String body) throws IOException {
        byte[] bytes=body.getBytes(StandardCharsets.UTF_8);
        c.setDoOutput(true);
        c.setRequestProperty("Content-Type","application/json; charset=utf-8");
        c.setFixedLengthStreamingMode(bytes.length);
        try(OutputStream out=c.getOutputStream()){out.write(bytes);}
    }
    static long copy(InputStream in,OutputStream out,long limit) throws IOException {
        long total=0; byte[] buf=new byte[64*1024];
        int read;
        while((read=in.read(buf))!=-1){
            total+=read;
            if(total>limit) throw new SizeExceeded();
            out.write(buf,0,read);
        }
        return total;
    }
    static String text(InputStream in,long max) throws IOException {
        ByteArrayOutputStream out=new ByteArrayOutputStream();
        copy(in,out,max);
        return out.toString("UTF-8");
    }
    static JSONObject checkedJson(HttpURLConnection c) throws Exception {
        try(InputStream in=input(c)){
            int status=c.getResponseCode();
            if(status==401||status==403)throw new SecurityException();
            if(status<200||status>=300)throw new IOException("サーバーが処理を受け付けませんでした。");
            return new JSONObject(text(in,1024*1024));
        }
    }
    static final class SizeExceeded extends IOException {}
    static final class UploadError extends IOException {
        UploadError(String message){super(message);}
    }
    static boolean isCloudId(String id){
        return id!=null && id.length()==65 && id.matches("i[0-9a-f]{64}");
    }
    // Recovery is only available after the native file picker and confirmation.
    // Do not expose this endpoint to the generic WebView GET/POST path allowlist.
    String upload(InputStream original,String filename,String recoveryId)throws Exception{
        if(recoveryId!=null&&!isCloudId(recoveryId))throw new UploadError("対象の写真を確認してください。");
        String name=filename.replaceAll("[\\\\/:*?\"<>|\\p{Cntrl}]","_");
        String sep="Lumen-"+UUID.randomUUID();
        HttpURLConnection c=open(recoveryId==null?"import":"recover/"+recoveryId,"POST");
        try{
            c.setDoOutput(true);c.setChunkedStreamingMode(65536);
            c.setRequestProperty("Content-Type","multipart/form-data; boundary="+sep);
            try(OutputStream out=c.getOutputStream()){
                out.write(("--"+sep+"\r\nContent-Disposition: form-data; name=\"file\"; filename=\""+name+"\"\r\nContent-Type: application/octet-stream\r\n\r\n").getBytes(StandardCharsets.UTF_8));
                copy(original,out,MAX_UPLOAD);
                out.write(("\r\n--"+sep+"--\r\n").getBytes(StandardCharsets.US_ASCII));
            }
            if(recoveryId==null)return checkedJson(c).getString("id");
            try(InputStream in=input(c)){
                int status=c.getResponseCode();
                if(status==413)throw new UploadError(SIZE_ERROR);
                if(status==401||status==403)throw new SecurityException();
                JSONObject result;
                try{result=new JSONObject(text(in,1024*1024));}
                catch(org.json.JSONException|SizeExceeded e){throw new UploadError("PC から復旧結果を取得できませんでした。");}
                if(status>=200 && status<300 && recoveryId.equals(result.opt("id"))
                        && Boolean.TRUE.equals(result.opt("recovered")))return recoveryId;
                Object detail=result.opt("detail");
                if(detail instanceof String && !((String)detail).trim().isEmpty() && ((String)detail).length()<=1024)
                    throw new UploadError((String)detail);
                throw new UploadError("原本の一致を確認できませんでした。対象のファイルを確認してください。");
            }
        }finally{c.disconnect();}
    }
    JSONObject requestJson(String name, JSONObject request) throws Exception {
        HttpURLConnection c=open(name,request==null?"GET":"POST");
        try {
            if(request!=null)jsonBody(c,request.toString());
            return checkedJson(c);
        } finally{c.disconnect();}
    }
    static String message(Throwable e) {
        if(e instanceof LocalEngine.EngineError)return e.getMessage();
        if(e instanceof SizeExceeded)return SIZE_ERROR;
        if(e instanceof UploadError)return e.getMessage();
        if(e instanceof SSLException||e instanceof CertificateException)
            return "サーバーの証明書を確認できません。日時を確認し、PC からもう一度ペアリングしてください。";
        if(e instanceof SecurityException)
            return "認証できません。PC で新しい招待リンクを作成してください。";
        if(e instanceof SocketTimeoutException)
            return "PC から応答がありません。接続先と LAN または Tailscale の接続を確認してください。";
        if(e instanceof IllegalArgumentException)return "接続先または招待リンクを確認してください。";
        return "PC に接続できません。LAN または Tailscale の接続と、PC の「Android 接続」に表示されたアドレスを確認してください。";
    }

    private static SecretKey key(boolean create) throws Exception {
        KeyStore store=KeyStore.getInstance("AndroidKeyStore");
        store.load(null);
        if(store.containsAlias(KEY))return (SecretKey)store.getKey(KEY,null);
        if(!create)throw new KeyStoreException();
        KeyGenerator gen=KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES,"AndroidKeyStore");
        gen.init(new KeyGenParameterSpec.Builder(KEY, KeyProperties.PURPOSE_ENCRYPT|KeyProperties.PURPOSE_DECRYPT)
                .setKeySize(256).setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build());
        return gen.generateKey();
    }
    private static SharedPreferences prefs(Context context){
        return context.getSharedPreferences("lumen-pair",Context.MODE_PRIVATE);
    }
    void store(Context context) throws Exception {
        Cipher c=Cipher.getInstance("AES/GCM/NoPadding");
        c.init(Cipher.ENCRYPT_MODE,key(true));
        String config=endpoint()+":"+fingerprint+":"+token;
        byte[] cipher=c.doFinal(config.getBytes(StandardCharsets.UTF_8));
        if (!prefs(context).edit().putString("data",Base64.encodeToString(cipher,Base64.NO_WRAP))
                .putString("iv",Base64.encodeToString(c.getIV(),Base64.NO_WRAP)).commit())
            throw new IOException();
    }
    static Server restore(Context context) throws Exception {
        SharedPreferences prefs=prefs(context);
        String stored=prefs.getString("data",null);
        if(stored==null)return null;
        Cipher c=Cipher.getInstance("AES/GCM/NoPadding");
        c.init(Cipher.DECRYPT_MODE,key(false),new GCMParameterSpec(128,Base64.decode(prefs.getString("iv",""),Base64.NO_WRAP)));
        String[] values=new String(c.doFinal(Base64.decode(stored,Base64.NO_WRAP)),StandardCharsets.UTF_8).split(":");
        if(values.length!=4||values[3].isEmpty()) throw invalid();
        return new Server(values[0],values[1],values[2],values[3]);
    }
    static void forget(Context context){prefs(context).edit().clear().apply();}
}
