package jp.lumenstudio.mobile;

import android.content.Context;
import android.content.SharedPreferences;
import android.content.pm.PackageInfo;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.Base64;
import java.io.*;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.security.KeyStore;
import java.security.SecureRandom;
import java.util.Map;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/**
 * Runs the same Rust engine as the desktop app inside this app, without a PC.
 * Android only executes files from the APK's native library folder, so both
 * programs ship as lib*.so and the engine folder links to them. The engine
 * listens on loopback and accepts only requests that carry a per-launch secret.
 * AI needs ONNX Runtime and stays on a paired PC.
 */
final class LocalEngine {
    static final class EngineError extends IOException {
        EngineError(String message){super(message);}
    }
    private static final String KEY="lumen.engine.v1";
    private static Process process;
    private static Server current;

    private LocalEngine(){}

    static synchronized Server start(Context context) throws Exception {
        if(process!=null&&process.isAlive()&&current!=null)return current;
        stop();
        File lib=new File(context.getApplicationInfo().nativeLibraryDir);
        File engine=new File(lib,"liblumen.so");
        if(!engine.isFile())
            throw new EngineError("この端末の CPU に対応した現像エンジンが見つかりません。PC と接続して使ってください。");
        File root=new File(context.getFilesDir(),"engine");
        prepare(context,root,engine);
        File home=new File(context.getFilesDir(),"library");
        File temp=new File(context.getCacheDir(),"engine-temp");
        if(!home.isDirectory()&&!home.mkdirs()||!temp.isDirectory()&&!temp.mkdirs())
            throw new EngineError("現像用の保存領域を作成できません。");
        byte[] raw=new byte[32];
        new SecureRandom().nextBytes(raw);
        String secret=hex(raw);
        int port=freePort();
        ProcessBuilder builder=new ProcessBuilder(engine.getPath(),"--server")
                .directory(home).redirectErrorStream(true)
                .redirectOutput(new File(context.getCacheDir(),"engine.log"));
        Map<String,String> env=builder.environment();
        env.put("LUMEN_HOME",home.getPath());
        env.put("LUMEN_ROOT",root.getPath());
        env.put("LUMEN_PORT",String.valueOf(port));
        env.put("LUMEN_LOCAL_TOKEN",secret);
        env.put("LUMEN_STORAGE_KEY",storageKey(context));
        env.put("TMPDIR",temp.getPath());
        env.put("HOME",home.getPath());
        process=builder.start();
        Server target=Server.local(port,secret);
        long deadline=System.currentTimeMillis()+20_000;
        while(System.currentTimeMillis()<deadline){
            try{target.requestJson("status",null);current=target;return target;}
            catch(Exception e){
                if(!process.isAlive())break;
                Thread.sleep(150);
            }
        }
        stop();
        throw new EngineError("現像エンジンを起動できません。空き容量を確認し、アプリを起動し直してください。");
    }

    static synchronized void stop(){
        current=null;
        if(process!=null){process.destroy();process=null;}
    }

    // Unpack the lens database and the noise reduction network once per app update. LightCraft is built into liblumen.so.
    private static void prepare(Context context,File root,File engine) throws Exception {
        PackageInfo info=context.getPackageManager().getPackageInfo(context.getPackageName(),0);
        String stamp=info.lastUpdateTime+":"+engine.length();
        File marker=new File(root,".installed");
        if(marker.isFile()){
            try(InputStream in=new FileInputStream(marker)){if(stamp.equals(Server.text(in,256)))return;}
        }
        if(isLink(root))root.delete();else delete(root);
        File web=new File(root,"static");
        if(!web.mkdirs())throw new EngineError("現像エンジンを準備できません。");
        unpack(context,"lensfun",new File(root,"native/lensfun"));
        unpack(context,"models",new File(root,"models"));
        // The engine checks for its page; the app shows the UI bundled in the APK.
        copy(context,"static/index.html",new File(web,"index.html"));
        try(OutputStream out=new FileOutputStream(marker)){out.write(stamp.getBytes("UTF-8"));}
    }
    private static void unpack(Context context,String name,File target) throws Exception {
        if(!target.mkdirs())throw new EngineError("現像エンジンを準備できません。");
        String[] files=context.getAssets().list("engine/"+name);
        if(files!=null)for(String file:files)copy(context,"engine/"+name+"/"+file,new File(target,file));
    }
    private static void copy(Context context,String asset,File target) throws IOException {
        try(InputStream in=context.getAssets().open(asset);OutputStream out=new FileOutputStream(target)){
            Server.copy(in,out,64L*1024*1024);
        }
    }
    private static void delete(File f){
        File[] children=f.listFiles();
        if(children!=null)for(File c:children){
            // Do not follow the link into the read-only library folder.
            if(c.isDirectory()&&!isLink(c))delete(c);else c.delete();
        }
        f.delete();
    }
    private static boolean isLink(File f){
        return java.nio.file.Files.isSymbolicLink(f.toPath());
    }
    private static int freePort() throws IOException {
        try(ServerSocket s=new ServerSocket(0,1,InetAddress.getByName("127.0.0.1"))){return s.getLocalPort();}
    }
    private static String hex(byte[] bytes){
        StringBuilder b=new StringBuilder();
        for(byte x:bytes)b.append(String.format(java.util.Locale.ROOT,"%02x",x&255));
        return b.toString();
    }

    // A random data key encrypts the Immich URL and API key in the engine's
    // settings. It is stored only wrapped by a non-exportable Android Keystore key.
    private static String storageKey(Context context) throws Exception {
        SharedPreferences prefs=context.getSharedPreferences("lumen-engine",Context.MODE_PRIVATE);
        KeyStore store=KeyStore.getInstance("AndroidKeyStore");
        store.load(null);
        if(!store.containsAlias(KEY)){
            KeyGenerator gen=KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES,"AndroidKeyStore");
            gen.init(new KeyGenParameterSpec.Builder(KEY,KeyProperties.PURPOSE_ENCRYPT|KeyProperties.PURPOSE_DECRYPT)
                    .setKeySize(256).setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build());
            gen.generateKey();
            prefs.edit().clear().commit();
        }
        SecretKey wrap=(SecretKey)store.getKey(KEY,null);
        String data=prefs.getString("data",null), iv=prefs.getString("iv",null);
        if(data!=null&&iv!=null){
            try{
                Cipher c=Cipher.getInstance("AES/GCM/NoPadding");
                c.init(Cipher.DECRYPT_MODE,wrap,new GCMParameterSpec(128,Base64.decode(iv,Base64.NO_WRAP)));
                return Base64.encodeToString(c.doFinal(Base64.decode(data,Base64.NO_WRAP)),Base64.NO_WRAP);
            }catch(Exception ignored){
                // A restored or reset Keystore cannot open old settings. Start over;
                // the engine then asks for the Immich connection again.
            }
        }
        byte[] raw=new byte[32];
        new SecureRandom().nextBytes(raw);
        Cipher c=Cipher.getInstance("AES/GCM/NoPadding");
        c.init(Cipher.ENCRYPT_MODE,wrap);
        byte[] sealed=c.doFinal(raw);
        if(!prefs.edit().putString("data",Base64.encodeToString(sealed,Base64.NO_WRAP))
                .putString("iv",Base64.encodeToString(c.getIV(),Base64.NO_WRAP)).commit())
            throw new EngineError("暗号化キーを保存できません。");
        return Base64.encodeToString(raw,Base64.NO_WRAP);
    }
}
