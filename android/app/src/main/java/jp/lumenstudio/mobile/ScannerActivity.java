package jp.lumenstudio.mobile;


import android.annotation.SuppressLint;
import android.app.Activity;
import android.content.Intent;
import android.graphics.*;
import android.hardware.Camera;
import android.os.Bundle;
import android.view.*;
import android.widget.*;
import com.google.zxing.*;
import com.google.zxing.common.HybridBinarizer;
import com.google.zxing.qrcode.QRCodeReader;
import java.util.*;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** Frames are decoded locally and discarded. No camera data goes to the PC. */
@SuppressWarnings("deprecation")
public final class ScannerActivity extends Activity implements SurfaceHolder.Callback {
    private Camera camera;
    private SurfaceView preview;
    private FrameLayout root;
    private SurfaceHolder holder;
    private boolean active;
    private final ExecutorService workers=Executors.newSingleThreadExecutor();
    private int imgWidth,imgHeight;
    private int dp(int v){return Math.round(getResources().getDisplayMetrics().density*v);}
    @Override protected void onCreate(Bundle saved){
        super.onCreate(saved);
        root=new FrameLayout(this);
        root.setBackgroundColor(Color.BLACK);
        setContentView(root);
        preview=new SurfaceView(this);
        root.addView(preview);
        preview.getHolder().addCallback(this);
        TextView instructions=new TextView(this);
        instructions.setBackgroundColor(0xcc111111);instructions.setTextColor(Color.WHITE);
        instructions.setTextSize(16);instructions.setGravity(Gravity.CENTER);
        instructions.setText(R.string.scan_instruction);
        instructions.setPadding(dp(24),dp(58),dp(24),dp(16));
        root.addView(instructions,new FrameLayout.LayoutParams(-1,-2,Gravity.TOP));
        Button b=new Button(this);b.setText("キャンセル");b.setOnClickListener(v->finish());
        FrameLayout.LayoutParams lp=new FrameLayout.LayoutParams(-2,-2,Gravity.BOTTOM|Gravity.CENTER_HORIZONTAL);
        lp.bottomMargin=dp(52);root.addView(b,lp);
    }
    @Override protected void onResume(){super.onResume();active=true;start();}
    @Override protected void onPause(){active=false;release();super.onPause();}
    @Override protected void onDestroy(){workers.shutdownNow();super.onDestroy();}
    public void surfaceCreated(SurfaceHolder h){holder=h;start();}
    public void surfaceChanged(SurfaceHolder h,int type,int width,int height){holder=h;start();}
    public void surfaceDestroyed(SurfaceHolder h){holder=null;release();}
    private void release(){
        Camera c=camera;camera=null;
        if(c!=null){try{c.setOneShotPreviewCallback(null);c.stopPreview();}catch(RuntimeException ignored){}c.release();}
    }
    @SuppressLint("MissingPermission")
    private void start(){
        if(!active||camera!=null||holder==null||isFinishing())return;
        try{
            int id=0;
            Camera.CameraInfo info=new Camera.CameraInfo();
            for(int i=0;i<Camera.getNumberOfCameras();i++){
                Camera.getCameraInfo(i,info);
                if(info.facing==Camera.CameraInfo.CAMERA_FACING_BACK){id=i;break;}
            }
            Camera.getCameraInfo(id,info);
            camera=Camera.open(id);
            Camera.Parameters p=camera.getParameters();
            Camera.Size chosen=Collections.min(p.getSupportedPreviewSizes(),Comparator.comparingInt(size->Math.abs(size.width-1280)+Math.abs(size.height-720)));
            imgWidth=chosen.width;imgHeight=chosen.height;
            p.setPreviewSize(imgWidth,imgHeight);p.setPreviewFormat(ImageFormat.NV21);
            if(p.getSupportedFocusModes().contains(Camera.Parameters.FOCUS_MODE_CONTINUOUS_PICTURE))
                p.setFocusMode(Camera.Parameters.FOCUS_MODE_CONTINUOUS_PICTURE);
            camera.setParameters(p);
            int rotation=getWindowManager().getDefaultDisplay().getRotation()*90;
            int angle=info.facing==Camera.CameraInfo.CAMERA_FACING_FRONT?(720-info.orientation-rotation)%360:(info.orientation-rotation+360)%360;
            camera.setDisplayOrientation(angle);
            int width=angle%180==0?imgWidth:imgHeight,height=angle%180==0?imgHeight:imgWidth;
            float fit=Math.min((float)root.getWidth()/width,(float)root.getHeight()/height);
            if(fit>0)preview.setLayoutParams(new FrameLayout.LayoutParams(Math.round(width*fit),Math.round(height*fit),Gravity.CENTER));
            camera.setPreviewDisplay(holder);camera.startPreview();
            again(camera);
        }catch(Exception e){release();finish();}
    }
    private void again(Camera current){
        if(current==null||camera!=current||!active||isFinishing())return;
        try{current.setOneShotPreviewCallback((data,source)->{
            if(source!=camera||!active||workers.isShutdown())return;
            int width=imgWidth,height=imgHeight;
            workers.execute(()->{
                String payload=null;
                try{
                    PlanarYUVLuminanceSource lum=new PlanarYUVLuminanceSource(data,width,height,0,0,width,height,false);
                    Result result=new QRCodeReader().decode(new BinaryBitmap(new HybridBinarizer(lum)));
                    new Server.Invite(result.getText());
                    payload=result.getText();
                }catch(Exception ignored){}
                String valid=payload;
                runOnUiThread(()->{
                    if(camera!=source||!active||isFinishing())return;
                    if(valid!=null){
                        setResult(RESULT_OK,new Intent().putExtra("invite",valid));finish();
                    }else preview.postDelayed(()->again(source),130);
                });
            });
        });}catch(RuntimeException e){finish();}
    }
}
