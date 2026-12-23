package ch.tim.projectnotes;

import android.view.MotionEvent;
import com.google.androidgamesdk.GameActivity;

public class MainActivity extends GameActivity {
    static {
        System.loadLibrary("pnandroid");
    }

    private static native void toolType(int tool);

    // Die Oberfläche in Rust sieht nur Berührungen; ob Finger oder Stift, sagt nur Android.
    @Override
    public boolean dispatchTouchEvent(MotionEvent event) {
        toolType(event.getToolType(event.getActionIndex()));
        return super.dispatchTouchEvent(event);
    }
}
