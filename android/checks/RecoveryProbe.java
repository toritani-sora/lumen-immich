package jp.lumenstudio.mobile;

import java.io.*;
import java.net.*;
import java.nio.charset.StandardCharsets;
import java.security.cert.Certificate;
import javax.net.ssl.HttpsURLConnection;

/**
 * Standalone JDK probe. Run with the Android SDK stubs and Apache-licensed
 * com.vaadin.external.google:android-json:0.0.20131108.vaadin1 first on the classpath.
 * URL handlers are replaced in this test process. No sockets or real files are used.
 */
public final class RecoveryProbe {
    private static final String ID="i"+"ab".repeat(32);
    private static final String OK="{\"id\":\""+ID+"\",\"recovered\":true}";
    private static int status=200, opened, closed;
    private static String reply=OK;
    private static Server server;
    private static Mock latest;
    private static void check(boolean ok){if(!ok)throw new AssertionError();}

    private static final class Mock extends HttpsURLConnection {
        final ByteArrayOutputStream prefix=new ByteArrayOutputStream();
        long sent;
        Mock(URL url){super(url);opened++;}
        public void connect(){}
        public boolean usingProxy(){return false;}
        public void disconnect(){closed++;}
        public Certificate[] getServerCertificates(){throw new AssertionError();}
        public Certificate[] getLocalCertificates(){throw new AssertionError();}
        public String getCipherSuite(){throw new AssertionError();}
        public int getResponseCode(){return status;}
        public InputStream getInputStream(){return new ByteArrayInputStream(reply.getBytes(StandardCharsets.UTF_8));}
        public InputStream getErrorStream(){return getInputStream();}
        public OutputStream getOutputStream(){
            check(chunkLength>0&&getDoOutput()&&!getInstanceFollowRedirects()&&!getUseCaches());
            check(getRequestMethod().equals("POST")&&getRequestProperty("X-Lumen").equals("1"));
            check(getRequestProperty("Content-Type").startsWith("multipart/form-data; boundary=Lumen-"));
            return new OutputStream(){
                public void write(int b){throw new AssertionError();}
                public void write(byte[] b,int pos,int n){
                    if(sent+n<4096)prefix.write(b,pos,n);
                    sent+=n;
                }
            };
        }
    }

    private static InputStream synthetic(long size){
        return new InputStream(){
            long left=size;
            public int read(){throw new AssertionError();}
            public int read(byte[] buffer,int offset,int count){
                if(left==0)return -1;
                int n=(int)Math.min(count,left);left-=n;return n;
            }
        };
    }
    private static String send(String id,long size)throws Exception{
        try(InputStream data=synthetic(size)){return server.upload(data,"camera\"\r\n.raw",id);}
    }
    private static void reject(int code,String body,String detail)throws Exception{
        reply=body;status=code;
        try{send(ID,4);throw new AssertionError("unexpected success");}
        catch(Server.UploadError|SecurityException expected){
            check(!Server.message(expected).isEmpty());
            if(detail!=null)check(detail.equals(Server.message(expected)));
        }
    }
    public static void main(String[] args)throws Exception{
        URL.setURLStreamHandlerFactory(protocol->protocol.equals("https")?new URLStreamHandler(){
            protected URLConnection openConnection(URL u,Proxy p){check(p==Proxy.NO_PROXY);return latest=new Mock(u);}
            protected URLConnection openConnection(URL u){throw new AssertionError();}
        }:null);
        server=new Server.Invite(Server.PREFIX+"127.0.0.1~47640~"+"f".repeat(64)+"~"+"b".repeat(32)).address;
        check(!Server.isCloudId(null));
        for(String invalid:new String[]{ID.toUpperCase(),ID+"0",ID.substring(1),"",ID+"?x","i"+"g".repeat(64)}){
            try{send(invalid,2);throw new AssertionError();}catch(Server.UploadError expected){}
        }
        try{Server.path("/api/recover/"+ID);throw new AssertionError();}catch(IllegalArgumentException expected){}
        check(opened==0&&ID.equals(send(ID,4)));
        check(latest.getURL().getPath().equals("/api/recover/"+ID));
        String body=latest.prefix.toString("UTF-8");
        check(body.contains("name=\"file\"; filename=\"camera___.raw\"")&&body.endsWith("--\r\n"));
        check(Server.MAX_UPLOAD==512L*1024*1024&&ID.equals(send(ID,Server.MAX_UPLOAD)));
        try{send(ID,Server.MAX_UPLOAD+1);throw new AssertionError();}catch(Server.SizeExceeded expected){}
        check(latest.sent<Server.MAX_UPLOAD+1024);
        reject(200,OK.replace(ID,"i"+"0".repeat(64)),null);
        reject(200,OK.replace("true","\"true\""),null);
        reject(200,OK.replace("true","false"),null);
        reject(200,"not JSON",null);
        reject(500,OK,null);
        reject(401,"{}",null);
        reject(413,"file too big",Server.SIZE_ERROR);
        reject(422,"{\"detail\":\"原本が異なります。\"}","原本が異なります。");
        status=200;reply="{\"id\":\"local-only\"}";
        check("local-only".equals(send(null,4))&&latest.getURL().getPath().equals("/api/import"));
        check(opened==closed);
        System.out.println("PASS recovery ID, multipart, 512 MiB limit, HTTP status and detail, strict confirmation, import, cleanup");
    }
}
