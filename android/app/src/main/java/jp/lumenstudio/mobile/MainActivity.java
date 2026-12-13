package jp.lumenstudio.mobile;


import android.Manifest;
import android.app.*;
import android.content.*;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.graphics.*;
import android.graphics.drawable.GradientDrawable;
import android.net.Uri;
import android.os.*;
import android.provider.OpenableColumns;
import android.text.InputType;
import android.view.*;
import android.webkit.*;
import android.widget.*;
import org.json.*;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.util.*;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

public final class MainActivity extends Activity {
    private static final int CAMERA=40, SCAN=41, PICK=42, RECIPE=43, SAVE=44, RECOVER=45;
    private static final int MATCH=-1, WRAP=-2, LIGHT=0xfff0f3f7, GREY=0xffaeb7bf, BLUE=0xff7bccff;
    private final ExecutorService io=Executors.newFixedThreadPool(2);
    private FrameLayout root;
    private WebView web;
    Transport transport;
    // server is the active target: the in-app engine or the paired PC.
    private Server server, paired;
    private Transport.Reply pending;
    private String recoveryId;
    private boolean busy;
    private EditText invite;
    private TextView status;
    private LinearLayout content;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        root=new FrameLayout(this);
        root.setBackgroundColor(0xff18191b);
        if(Build.VERSION.SDK_INT>=30){
            getWindow().setDecorFitsSystemWindows(false);
            root.setOnApplyWindowInsetsListener((v,insets)->{
                Insets b=insets.getInsets(WindowInsets.Type.systemBars()|WindowInsets.Type.displayCutout()|WindowInsets.Type.ime());
                v.setPadding(b.left,b.top,b.right,b.bottom);
                return WindowInsets.CONSUMED;
            });
        }
        setContentView(root);
        if(Build.VERSION.SDK_INT>=33)getOnBackInvokedDispatcher().registerOnBackInvokedCallback(0,this::back);
        File[] previous=cache().listFiles();
        if(previous!=null)for(File f:previous)if(f.getName().startsWith("reply-"))f.delete();
        String warning="";
        try{paired=Server.restore(this);}
        catch(Exception e){warning="接続情報を読み込めません。PC で新しい招待を作成してください。";}
        server=paired;
        if(!handle(getIntent())){
            if(localMode())startLocal(warning);
            else if(server!=null)openEditor();
            else pairScreen("",warning);
        }
    }
    private SharedPreferences modePrefs(){return getSharedPreferences("lumen-mode",MODE_PRIVATE);}
    private boolean localMode(){return "local".equals(modePrefs().getString("mode",""));}
    private void setLocalMode(boolean on){modePrefs().edit().putString("mode",on?"local":"pc").apply();}
    /** Develop on this phone with the bundled engine. Immich is reached directly. */
    private void startLocal(String note){
        if(busy)return;
        busy=true;
        disposeEditor();
        pairScreen("",note.isEmpty()?"このスマホの現像エンジンを起動しています…":note);
        io.execute(()->{
            try{
                Server engine=LocalEngine.start(this);
                runOnUiThread(()->{
                    busy=false;
                    if(isDestroyed())return;
                    setLocalMode(true);
                    server=engine;
                    disposeEditor();openEditor();
                });
            }catch(Exception e){
                runOnUiThread(()->{
                    busy=false;
                    if(isDestroyed())return;
                    server=paired;
                    pairScreen("",Server.message(e));
                });
            }
        });
    }
    private void usePc(){
        if(paired==null){pairScreen("","PC 版 Lumen の「Android と接続」に表示された QR コードを読み取ってください。");return;}
        setLocalMode(false);
        LocalEngine.stop();
        server=paired;
        disposeEditor();openEditor();
    }
    @Override protected void onNewIntent(Intent intent){
        super.onNewIntent(intent);
        if(!busy)handle(intent);
    }
    private boolean handle(Intent intent){
        if(intent!=null&&Intent.ACTION_VIEW.equals(intent.getAction())&&intent.getData()!=null){
            String link=intent.getDataString();
            setIntent(new Intent(Intent.ACTION_MAIN));
            if(link.length()>200)link="";
            pairScreen(link,"リンクの送信元と接続先を確認してから接続してください。");
            return true;
        }
        return false;
    }
    private File cache(){File f=new File(getCacheDir(),"replies");f.mkdirs();return f;}
    File temporaryFile() throws IOException {return File.createTempFile("reply-",".tmp",cache());}
    private void disposeEditor(){
        if(transport!=null){transport.close();transport=null;}
        if(web!=null){
            root.removeView(web);web.stopLoading();web.destroy();web=null;
        }
    }
    @Override protected void onDestroy(){
        disposeEditor();
        if(isFinishing())LocalEngine.stop();
        if(pending!=null)pending.remove();
        io.shutdownNow();super.onDestroy();
    }
    // API 33+ uses OnBackInvokedDispatcher above. Android 8-12 call the legacy method.
    @android.annotation.SuppressLint("GestureBackNavigation")
    @Override public void onBackPressed(){back();}
    private void back(){
        if(busy)return;
        if(!editing()){
            if(server!=null){openEditor();return;}
            moveTaskToBack(true);return;
        }
        web.evaluateJavascript("typeof window.LumenBack === 'function' && window.LumenBack()",result->{
            if(!"true".equals(result))moveTaskToBack(true);
        });
    }
    private boolean editing(){return web!=null&&web.getVisibility()==View.VISIBLE&&root.getChildCount()==1;}

    private void openEditor(){
        invite=null;status=null;content=null;
        if(web!=null){
            while(root.getChildCount()>1)root.removeViewAt(1);
            web.setVisibility(View.VISIBLE);web.requestFocus();return;
        }
        root.removeAllViews();
        web=new WebView(this);
        web.setBackgroundColor(0xff181818);
        web.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS);
        transport=new Transport(this,web,server);
        root.addView(web,new FrameLayout.LayoutParams(MATCH,MATCH));
        web.loadUrl(Transport.ORIGIN+"/");
    }
    private int dp(int x){return Math.round(x*getResources().getDisplayMetrics().density);}
    private GradientDrawable round(int fill,int radius,int edge){
        GradientDrawable g=new GradientDrawable();
        g.setColor(fill);g.setCornerRadius(dp(radius));if(edge!=0)g.setStroke(dp(1),edge);
        return g;
    }
    private void add(View child,int top,int height){
        LinearLayout.LayoutParams lp=new LinearLayout.LayoutParams(MATCH,height==WRAP?WRAP:dp(height));
        lp.topMargin=dp(top);content.addView(child,lp);
    }
    private TextView text(String value,int size,int color,boolean bold,int top){
        TextView v=new TextView(this);
        v.setText(value);v.setTextColor(color);v.setTextSize(size);v.setLineSpacing(dp(2),1.1f);
        if(bold)v.setTypeface(Typeface.create("sans-serif-medium",Typeface.NORMAL));
        add(v,top,WRAP);return v;
    }
    private Button button(String label,boolean primary,int gap,Runnable run){
        Button b=new Button(this);
        b.setText(label);b.setTextColor(primary?0xff001e32:LIGHT);b.setTextSize(15);
        b.setTypeface(Typeface.create("sans-serif-medium",Typeface.NORMAL));
        b.setAllCaps(false);b.setBackground(round(primary?BLUE:0xff2d3034,26,primary?0:0xff42474d));
        b.setOnClickListener(v->{if(!busy)run.run();});
        add(b,gap,50);return b;
    }
    private void pairScreen(String code,String note){
        if(web!=null)web.setVisibility(View.GONE);
        while(root.getChildCount()>(web==null?0:1))root.removeViewAt(root.getChildCount()-1);
        ScrollView scroll=new ScrollView(this);
        scroll.setFillViewport(true);
        LinearLayout center=new LinearLayout(this);center.setOrientation(LinearLayout.VERTICAL);
        center.setGravity(Gravity.CENTER);
        content=new LinearLayout(this);content.setOrientation(LinearLayout.VERTICAL);
        content.setPadding(dp(26),dp(35),dp(26),dp(32));
        center.addView(content,new LinearLayout.LayoutParams(MATCH,WRAP));
        scroll.addView(center,new ScrollView.LayoutParams(MATCH,WRAP));
        root.addView(scroll,new FrameLayout.LayoutParams(MATCH,MATCH,Gravity.CENTER));
        scroll.addOnLayoutChangeListener((v,l,t,r,b,ol,ot,or,ob)->{
            int side=Math.max(0,((r-l)-dp(510))/2);
            if(center.getPaddingLeft()!=side)center.setPadding(side,0,side,0);
        });
        ImageView icon=new ImageView(this);
        icon.setImageResource(R.drawable.ic_mark);icon.setScaleType(ImageView.ScaleType.FIT_START);
        add(icon,0,54);
        text("Lumen",29,LIGHT,true,14);
        text("PC とペアリング",20,LIGHT,true,24);
        text("PC とスマートフォンを同じ LAN または Tailscale のネットワークに接続し、PC 版 Lumen の「Android 接続」で QR コードを表示します。RAW 現像と AI 処理は PC で実行されます。",14,GREY,false,8);
        button("QR コードを読み取る",true,22,this::scan);
        text("招待リンク",13,GREY,true,22);
        invite=new EditText(this);
        invite.setHint("lumen://pair#…");invite.setSingleLine(true);
        invite.setInputType(InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_VARIATION_PASSWORD|InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        invite.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO);invite.setSaveEnabled(false);
        invite.setPadding(dp(14),0,dp(14),0);
        invite.setBackground(round(0xff101113,10,0xff45484d));invite.setTextSize(14);
        invite.setTextColor(LIGHT);invite.setHintTextColor(0xff838c96);
        invite.setText(code);add(invite,6,48);
        button("接続",false,12,()->confirmPair(invite.getText().toString()));
        status=text(note,13,BLUE,false,10);
        if(server!=null)button("現在の接続に戻る",false,8,this::openEditor);
        text("PC なしで使う",20,LIGHT,true,30);
        text("このスマホから Immich に直接接続し、RAW 現像と書き出しをスマホで行います。AI ノイズ除去、AI マスク、AI 削除は PC と接続したときに使えます。",14,GREY,false,8);
        button(server!=null&&server.local?"このスマホで続ける":"このスマホだけで使う",server==null||!server.local,14,()->{
            if(server!=null&&server.local)openEditor();else startLocal("");
        });
        text("接続設定はこの端末に保存されます。",12,GREY,false,17);
    }
    private void confirmPair(String input){
        final Server.Invite link;
        try{link=new Server.Invite(input);}catch(Exception e){status.setText(Server.message(e));return;}
        String desc=link.address.endpoint()+"\n\n信頼する PC で発行したリンクだけを使ってください。";
        if(server!=null)desc+="\n\nこの端末の現在の接続情報は置き換わります。未保存の変更は破棄されます。以前の端末登録は元の PC から解除できます。";
        new AlertDialog.Builder(this).setTitle("この PC に接続しますか？").setMessage(desc)
                .setNegativeButton("キャンセル",null).setPositiveButton("接続",(d,w)->connect(link,null)).show();
    }
    private void connect(Server.Invite link,Server target){
        busy=true;
        if(status!=null)status.setText(R.string.connecting);
        io.execute(()->{
            try{
                Server result=target;
                if(link!=null)result=link.pair();
                else result.requestJson("status",null);
                result.store(this);
                Server accepted=result;
                runOnUiThread(()->{
                    if(isDestroyed())return;
                    busy=false;
                    boolean wasLocal=server!=null&&server.local;
                    paired=accepted;
                    server=accepted;
                    setLocalMode(false);
                    if(wasLocal)LocalEngine.stop();
                    if(link==null&&transport!=null&&!wasLocal){transport.reconnect(accepted);return;}
                    disposeEditor();openEditor();
                });
            }catch(Exception e){
                runOnUiThread(()->{
                    busy=false;
                    if(isDestroyed())return;
                    if(status!=null)status.setText(Server.message(e));else toast(Server.message(e));
                });
            }
        });
    }
    void settings(){
        if(server==null||busy)return;
        if(server.local){
            String[] choices={paired!=null?"PC に接続して AI を使う（"+paired.endpoint()+"）":"PC とペアリングして AI を使う","現像エンジンを再起動","ライセンス"};
            new AlertDialog.Builder(this).setTitle("Lumen　このスマホで現像").setItems(choices,(dlg,i)->{
                switch(i){
                    case 0: usePc();break;
                    case 1: LocalEngine.stop();startLocal("");break;
                    case 2: licenses();break;
                }
            }).setNegativeButton("閉じる",null).show();
            return;
        }
        String[] choices={"サーバーに再接続","接続先の IP・ポートを変更","新しい QR またはリンクで接続","この端末の接続を解除","このスマホだけで使う（PC なし）","ライセンス"};
        new AlertDialog.Builder(this).setTitle("Lumen　"+server.endpoint()).setItems(choices,(dlg,i)->{
            switch(i){
                case 0: connect(null,server);break;
                case 1: moveHost();break;
                case 2: pairScreen("","");break;
                case 3: confirmUnpair();break;
                case 4: startLocal("");break;
                case 5: licenses();break;
            }
        }).setNegativeButton("閉じる",null).show();
    }
    private void licenses(){
        String[] labels={"ZXing Core 3.5.4","Lucide","BIZ UDPGothic","LightCraft","Lensfun レンズデータ","Rust ライブラリ"};
        String[] files={"licenses/ZXing-LICENSE.txt","static/LUCIDE-LICENSE.txt","static/OFL-BIZ.txt",
                "licenses/lightcraft/NOTICE","engine/lensfun/COPYING.CC_BY-SA_3.0","licenses/RUST-LICENSES.txt"};
        new AlertDialog.Builder(this).setTitle("ライセンス").setItems(labels,(dlg,i)->{
            try(InputStream in=getAssets().open(files[i])){
                String txt=Server.text(in,4*1024*1024);
                if(i==3)for(String extra:new String[]{"LICENSE-MIT","LICENSE-APACHE"})
                    try(InputStream more=getAssets().open("licenses/lightcraft/"+extra)){txt+="\n\n"+Server.text(more,1024*1024);}
                if(i==0)try(InputStream credit=getAssets().open("licenses/ZXing-NOTICE.txt")){
                    txt=Server.text(credit,8192)+"\n"+txt;
                }
                new AlertDialog.Builder(this).setTitle(labels[i]).setMessage(txt).setPositiveButton("閉じる",null).show();
            }catch(IOException e){toast("ライセンスを表示できません。");}
        }).show();
    }
    private void moveHost(){
        EditText field=new EditText(this);field.setSingleLine(true);field.setText(server.endpoint());
        field.setInputType(InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_VARIATION_URI);
        new AlertDialog.Builder(this).setTitle("接続先を変更").setMessage("同じ PC の LAN または Tailscale の IPv4 アドレスとポートを入力してください。登録時の証明書と照合します。")
            .setView(field).setNegativeButton("キャンセル",null).setPositiveButton("確認して保存",(dlg,w)->{
                try{connect(null,server.relocate(field.getText().toString()));}
                catch(Exception e){toast("192.168.1.2:47640 または 100.80.1.2:47640 のように入力してください。");}
            }).show();
    }
    private void confirmUnpair(){
        new AlertDialog.Builder(this).setTitle("この端末の接続を解除")
                .setMessage("PC に登録解除を依頼し、端末の接続情報を消去します。写真や PC の編集データは残ります。未保存の変更は破棄されます。")
                .setNegativeButton("キャンセル",null).setPositiveButton("解除",(dlg,w)->{
                    busy=true;Server old=server;disposeEditor();
                    pairScreen("","接続を解除しています…");
                    io.execute(()->{
                        boolean revoked=false;
                        try{revoked=old.requestJson("unpair",new JSONObject()).optBoolean("revoked");}catch(Exception ignored){}
                        Server.forget(this);
                        String message=revoked?"接続を解除しました。":"端末から接続情報を消去しました。PC 側の端末登録もご確認ください。";
                        runOnUiThread(()->{
                            server=null;paired=null;busy=false;
                            if(!isDestroyed())pairScreen("",message);
                        });
                    });
                }).show();
    }
    private void toast(String s){Toast.makeText(this,s,Toast.LENGTH_LONG).show();}
    private void scan(){
        if(checkSelfPermission(Manifest.permission.CAMERA)!=PackageManager.PERMISSION_GRANTED)
            requestPermissions(new String[]{Manifest.permission.CAMERA},CAMERA);
        else startActivityForResult(new Intent(this,ScannerActivity.class),SCAN);
    }
    @Override public void onRequestPermissionsResult(int code,String[] names,int[] grants){
        super.onRequestPermissionsResult(code,names,grants);
        if(code==CAMERA){
            if(grants.length>0&&grants[0]==PackageManager.PERMISSION_GRANTED)scan();
            else if(status!=null)status.setText(R.string.no_camera);
        }
    }

    void pick(boolean recipe){
        if(pending!=null||busy)return;
        Intent i=new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
            .setType("*/*").putExtra(Intent.EXTRA_ALLOW_MULTIPLE,!recipe);
        try{startActivityForResult(i,recipe?RECIPE:PICK);}
        catch(ActivityNotFoundException e){toast("ファイル選択を開けません。");}
    }
    private void recovered(String id,boolean ok,String message){
        if(transport!=null)transport.callback("LumenRecovered",JSONObject.quote(id)+","+ok+","+JSONObject.quote(message));
    }
    private void finishRecovery(boolean ok,String message){
        if(recoveryId==null)return;
        String id=recoveryId;
        recoveryId=null;busy=false;
        recovered(id,ok,message);
    }
    void recoverRaw(String id){
        if(!Server.isCloudId(id)){
            recovered(id==null||id.length()>128?"":id,false,"対象の写真を確認してください。");return;
        }
        if(!editing()||server==null||pending!=null||busy){
            recovered(id,false,"ほかの操作が完了してからお試しください。");return;
        }
        // Keep the same paired PC throughout selection, confirmation and upload.
        busy=true;recoveryId=id;
        Intent pick=new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
                .setType("*/*").putExtra(Intent.EXTRA_ALLOW_MULTIPLE,false);
        try{startActivityForResult(pick,RECOVER);}
        catch(ActivityNotFoundException|SecurityException e){finishRecovery(false,"ファイル選択を開けません。");}
    }
    private void confirmRecovery(Intent selection){
        if(recoveryId==null)return;
        if(selection==null){finishRecovery(false,"");return;}
        Uri uri=selection.getData();
        ClipData clip=selection.getClipData();
        if(clip!=null){
            Uri single=clip.getItemCount()==1?clip.getItemAt(0).getUri():null;
            if(single==null || uri!=null&&!uri.equals(single)){
                finishRecovery(false,"原本を 1 件だけ選択してください。");return;
            }
            uri=single;
        }
        if(uri==null||!"content".equals(uri.getScheme())||uri.getAuthority()==null||uri.getAuthority().isEmpty()){
            finishRecovery(false,"選択したファイルを開けません。");return;
        }
        Uri original=uri;
        String id=recoveryId;
        Server target=server;
        new AlertDialog.Builder(this).setTitle("原本のコピーを PC に送信しますか？")
            .setMessage("選択した 1 件をペアリング済みの PC（"+target.endpoint()+"）にのみ送信します。対象の写真と一致した場合に限り、PC に保存します。端末と Immich のファイルは変更しません。")
            .setNegativeButton("キャンセル",(d,w)->finishRecovery(false,""))
            .setOnCancelListener(d->finishRecovery(false,""))
            .setPositiveButton("PC に送信",(d,w)->{
                if(target!=server||!id.equals(recoveryId)){finishRecovery(false,"接続先を確認してください。");return;}
                io.execute(()->{
                    try{
                        upload(original,target,id);
                        runOnUiThread(()->finishRecovery(true,""));
                    }catch(Exception e){runOnUiThread(()->finishRecovery(false,Server.message(e)));}
                });
            }).show();
    }
    void saveText(String name,String text){
        try{
            File file=temporaryFile();
            try(FileOutputStream out=new FileOutputStream(file)){out.write(text.getBytes(StandardCharsets.UTF_8));}
            save(new Transport.Reply(file,"application/json"),name);
        }catch(IOException e){saved(false,"設定を書き出せません。");}
    }
    void save(Transport.Reply part,String name){
        if(part==null||pending!=null||recoveryId!=null){
            if(part!=null)part.remove();
            saved(false,"保存するデータを確認してください。");return;
        }
        pending=part;
        String safe=name.replaceAll("[\\\\/:*?\"<>|\\p{Cntrl}]","_");
        Intent i=new Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
                .setType(part.mime).putExtra(Intent.EXTRA_TITLE,safe);
        try{startActivityForResult(i,SAVE);}
        catch(ActivityNotFoundException e){pending=null;part.remove();saved(false,"保存先を選択できません。");}
    }
    private void saved(boolean ok,String s){if(transport!=null)transport.callback("LumenSaved",ok+","+JSONObject.quote(s));}
    private void saveResult(Uri uri){
        final Transport.Reply current=pending;
        pending=null;
        if(current==null)return;
        if(uri==null){current.remove();saved(false,"保存をキャンセルしました。");return;}
        io.execute(()->{
            try(FileInputStream in=new FileInputStream(current.file);OutputStream out=getContentResolver().openOutputStream(uri,"wt")){
                if(out==null)throw new IOException();
                Server.copy(in,out,Long.MAX_VALUE);out.flush();
            }catch(Exception e){runOnUiThread(()->saved(false,"保存できません。空き容量と保存先を確認してください。"));return;}
            finally{current.remove();}
            runOnUiThread(()->saved(true,"端末に保存しました。"));
        });
    }
    private void readRecipe(Uri uri){
        Transport dst=transport;
        io.execute(()->{
            try(InputStream input=getContentResolver().openInputStream(uri)){
                String txt=Server.text(input,8_100_000);
                dst.callback("LumenRecipe",JSONObject.quote(txt)+",''");
            }catch(Exception e){dst.callback("LumenRecipe","'','編集設定を読み込めません。'");}
        });
    }
    private String upload(Uri uri,Server target,String rawId)throws Exception{
        String name=null;
        InputStream selected;
        try{
            try(Cursor cur=getContentResolver().query(uri,new String[]{OpenableColumns.DISPLAY_NAME,OpenableColumns.SIZE},null,null,null)){
                if(cur!=null&&cur.moveToFirst()){
                    int label=cur.getColumnIndex(OpenableColumns.DISPLAY_NAME),size=cur.getColumnIndex(OpenableColumns.SIZE);
                    if(label>=0)name=cur.getString(label);
                    if(size>=0&&!cur.isNull(size)&&cur.getLong(size)>Server.MAX_UPLOAD)throw new Server.SizeExceeded();
                }
            }
            if(name==null||!name.contains(".")){
                if(rawId==null)throw new IOException();
                name="original.raw";
            }
            selected=getContentResolver().openInputStream(uri);
            if(selected==null)throw new FileNotFoundException();
        }catch(SecurityException|FileNotFoundException e){
            throw new Server.UploadError("選択したファイルを読み込めません。");
        }
        try(InputStream in=selected){return target.upload(in,name,rawId);}
    }
    private void sendPhotos(List<Uri> list){
        Server current=server;Transport dst=transport;
        busy=true;toast("PC に "+list.size()+" 枚の写真を追加しています。");
        io.execute(()->{
            JSONArray ids=new JSONArray();int failures=0;
            for(Uri u:list){
                if(isDestroyed())break;
                try{ids.put(upload(u,current,null));}catch(Exception e){failures++;}
            }
            String msg=failures==0?"":failures+" 枚を追加できません。形式、接続、容量（1 枚 512 MB まで）を確認してください。";
            runOnUiThread(()->{busy=false;dst.callback("LumenImported",ids+","+JSONObject.quote(msg));});
        });
    }
    @Override protected void onActivityResult(int request,int result,Intent data){
        super.onActivityResult(request,result,data);
        Intent chosen=result==RESULT_OK?data:null;
        Uri uri=chosen!=null?chosen.getData():null;
        if(uri!=null&&!"content".equals(uri.getScheme()))uri=null;
        if(request==SCAN){
            if(chosen!=null&&invite!=null){String link=chosen.getStringExtra("invite");invite.setText(link);confirmPair(link);}
            else if(status!=null)status.setText(R.string.no_scan);
            return;
        }
        if(transport==null)return;
        if(request==RECOVER){confirmRecovery(chosen);return;}
        if(request==SAVE){saveResult(uri);return;}
        if(request==RECIPE){
            if(uri!=null)readRecipe(uri);else transport.callback("LumenRecipe","'',''");
            return;
        }
        if(request!=PICK)return;
        LinkedHashSet<Uri> set=new LinkedHashSet<>();
        if(uri!=null)set.add(uri);
        ClipData clip=chosen==null?null:chosen.getClipData();
        if(clip!=null)for(int n=0;n<clip.getItemCount();n++){
            Uri u=clip.getItemAt(n).getUri();
            if(u!=null&&"content".equals(u.getScheme()))set.add(u);
        }
        if(set.isEmpty()){transport.callback("LumenImported","[],''");return;}
        if(set.size()>80){transport.callback("LumenImported","[],'1 回の追加は 80 枚までです。'");return;}
        new AlertDialog.Builder(this).setTitle("PC に写真を追加")
                .setMessage(server.endpoint()+" に "+set.size()+" 枚の原本を転送し、PC のローカルライブラリに保存します。")
                .setNegativeButton("キャンセル",(d,w)->transport.callback("LumenImported","[],''"))
                .setOnCancelListener(d->transport.callback("LumenImported","[],''"))
                .setPositiveButton("追加",(d,w)->sendPhotos(new ArrayList<>(set))).show();
    }
}
