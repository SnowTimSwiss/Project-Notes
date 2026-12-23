package ch.tim.projectnotes;

import android.os.Bundle;
import android.view.MotionEvent;
import android.view.View;
import androidx.core.graphics.Insets;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowCompat;
import androidx.core.view.WindowInsetsCompat;
import com.google.androidgamesdk.GameActivity;

public class MainActivity extends GameActivity {
    static {
        System.loadLibrary("pnandroid");
    }

    private static native void toolType(int tool);

    // Die Zeichenfläche um Statusleiste, Navigationsleiste, Kameraausschnitt und Tastatur
    // verkleinern: So muss sich die Oberfläche in Rust um nichts davon kümmern.
    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        WindowCompat.setDecorFitsSystemWindows(getWindow(), false);
        View content = findViewById(android.R.id.content);
        content.setBackgroundColor(0xfff8f8f8);
        WindowCompat.getInsetsController(getWindow(), content).setAppearanceLightStatusBars(true);
        WindowCompat.getInsetsController(getWindow(), content).setAppearanceLightNavigationBars(true);
        ViewCompat.setOnApplyWindowInsetsListener(content, (view, insets) -> {
            Insets i = insets.getInsets(WindowInsetsCompat.Type.systemBars()
                    | WindowInsetsCompat.Type.displayCutout() | WindowInsetsCompat.Type.ime());
            view.setPadding(i.left, i.top, i.right, i.bottom);
            return WindowInsetsCompat.CONSUMED;
        });
    }

    // Die Oberfläche in Rust sieht nur Berührungen; ob Finger oder Stift, sagt nur Android.
    @Override
    public boolean dispatchTouchEvent(MotionEvent event) {
        toolType(event.getToolType(event.getActionIndex()));
        return super.dispatchTouchEvent(event);
    }
}
