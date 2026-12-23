package ch.tim.projectnotes;

import android.Manifest;
import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.database.Cursor;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.provider.DocumentsContract;
import android.provider.OpenableColumns;
import android.provider.Settings;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.webkit.MimeTypeMap;

import androidx.activity.OnBackPressedCallback;
import androidx.core.content.FileProvider;
import androidx.core.graphics.Insets;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowCompat;
import androidx.core.view.WindowInsetsCompat;

import com.google.androidgamesdk.GameActivity;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.List;

/**
 * Was die Oberfläche in Rust nicht selbst kann: Berührungen mit Werkzeugart und Druck, die
 * Bildschirmtastatur, Zurück-Taste, Dateiauswahl, Zwischenablage und Berechtigungen.
 */
public class MainActivity extends GameActivity {
    static {
        System.loadLibrary("pnandroid");
    }

    private static native void nativeMotion(int action, int pointer, int tool, float x, float y, float pressure, int buttons);
    private static native void nativeScroll(float x, float y, float dx, float dy);
    private static native void nativeText(int move, int delete, String insert);
    private static native void nativeKey(int key, int meta, boolean down);
    private static native void nativeBack();
    private static native void nativePause();
    private static native void nativeShared(String[] paths);
    private static native void nativeFiles(int request, String[] paths);

    private static final int PERMISSION_MIC = 1;
    private static final int BACKGROUND = 0xfff8f8f8;

    private KeyboardView keyboard;
    private View content;
    private boolean dark;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        // Die Zeichenfläche um Statusleiste, Navigationsleiste, Kameraausschnitt und Tastatur
        // verkleinern: So muss sich die Oberfläche in Rust um nichts davon kümmern.
        WindowCompat.setDecorFitsSystemWindows(getWindow(), false);
        content = findViewById(android.R.id.content);
        setDark(isSystemDark());
        ViewCompat.setOnApplyWindowInsetsListener(content, (view, insets) -> {
            Insets i = insets.getInsets(WindowInsetsCompat.Type.systemBars()
                    | WindowInsetsCompat.Type.displayCutout() | WindowInsetsCompat.Type.ime());
            view.setPadding(i.left, i.top, i.right, i.bottom);
            return WindowInsetsCompat.CONSUMED;
        });
        keyboard = new KeyboardView(this, new KeyboardView.Listener() {
            @Override
            public void onText(int move, int delete, String insert) {
                nativeText(move, delete, insert);
            }
        });
        ((ViewGroup) content).addView(keyboard, new ViewGroup.LayoutParams(1, 1));
        getOnBackPressedDispatcher().addCallback(this, new OnBackPressedCallback(true) {
            @Override
            public void handleOnBackPressed() {
                nativeBack();
            }
        });
        if (state == null) {
            receive(getIntent());
        }
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        receive(intent);
    }

    /** "Teilen" aus einer anderen App: die Dateien kopieren und an die offene Seite reichen. */
    @SuppressWarnings("deprecation")
    private void receive(Intent intent) {
        if (intent == null) {
            return;
        }
        List<Uri> uris = new ArrayList<>();
        if (Intent.ACTION_SEND.equals(intent.getAction())) {
            Uri uri = intent.getParcelableExtra(Intent.EXTRA_STREAM);
            if (uri != null) {
                uris.add(uri);
            }
        } else if (Intent.ACTION_SEND_MULTIPLE.equals(intent.getAction())) {
            List<Uri> many = intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM);
            if (many != null) {
                uris.addAll(many);
            }
        }
        if (uris.isEmpty()) {
            return;
        }
        new Thread(() -> {
            List<String> paths = new ArrayList<>();
            for (int i = 0; i < uris.size(); i++) {
                try {
                    // Nie Dateien aus dem eigenen privaten Speicher übernehmen lassen.
                    Uri uri = uris.get(i);
                    if ("content".equals(uri.getScheme()) && !(getPackageName() + ".files").equals(uri.getAuthority())) {
                        paths.add(copyToCache(uri, i, "shared"));
                    }
                } catch (Exception e) {
                    android.util.Log.w("pn", "Geteilte Datei nicht lesbar", e);
                }
            }
            nativeShared(paths.toArray(new String[0]));
        }).start();
    }

    @Override
    protected void onPause() {
        nativePause();
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        super.onDestroy();
        // winit kann im selben Prozess keine zweite Ereignisschleife öffnen.
        if (isFinishing()) {
            android.os.Process.killProcess(android.os.Process.myPid());
        }
    }

    /* ---------- Berührung ---------- */

    private void send(MotionEvent e, int action, int index, float ox, float oy, int history) {
        boolean past = history >= 0;
        float x = past ? e.getHistoricalX(index, history) : e.getX(index);
        float y = past ? e.getHistoricalY(index, history) : e.getY(index);
        float p = past ? e.getHistoricalPressure(index, history) : e.getPressure(index);
        nativeMotion(action, e.getPointerId(index), e.getToolType(index), x - ox, y - oy, p, e.getButtonState());
    }

    @Override
    public boolean dispatchTouchEvent(MotionEvent e) {
        int[] at = new int[2];
        content.getLocationInWindow(at);
        float ox = at[0] + content.getPaddingLeft();
        float oy = at[1] + content.getPaddingTop();
        int action = e.getActionMasked();
        if (action == MotionEvent.ACTION_MOVE) {
            // Auch die Zwischenpunkte: sonst werden schnelle Striche eckig.
            for (int h = 0; h < e.getHistorySize(); h++) {
                for (int i = 0; i < e.getPointerCount(); i++) {
                    send(e, action, i, ox, oy, h);
                }
            }
            for (int i = 0; i < e.getPointerCount(); i++) {
                send(e, action, i, ox, oy, -1);
            }
        } else if (action == MotionEvent.ACTION_CANCEL) {
            for (int i = 0; i < e.getPointerCount(); i++) {
                send(e, action, i, ox, oy, -1);
            }
        } else {
            int a = action == MotionEvent.ACTION_POINTER_DOWN ? MotionEvent.ACTION_DOWN
                    : action == MotionEvent.ACTION_POINTER_UP ? MotionEvent.ACTION_UP : action;
            // Handballen, die Android als solche erkennt, kommen mit FLAG_CANCELED.
            if (a == MotionEvent.ACTION_UP && (e.getFlags() & MotionEvent.FLAG_CANCELED) != 0) {
                a = MotionEvent.ACTION_CANCEL;
            }
            send(e, a, e.getActionIndex(), ox, oy, -1);
        }
        return true;
    }

    @Override
    public boolean dispatchGenericMotionEvent(MotionEvent e) {
        int[] at = new int[2];
        content.getLocationInWindow(at);
        float ox = at[0] + content.getPaddingLeft();
        float oy = at[1] + content.getPaddingTop();
        switch (e.getActionMasked()) {
            case MotionEvent.ACTION_HOVER_MOVE:
                send(e, MotionEvent.ACTION_HOVER_MOVE, 0, ox, oy, -1);
                return true;
            case MotionEvent.ACTION_SCROLL:
                nativeScroll(e.getX() - ox, e.getY() - oy, e.getAxisValue(MotionEvent.AXIS_HSCROLL),
                        e.getAxisValue(MotionEvent.AXIS_VSCROLL));
                return true;
            default:
                return super.dispatchGenericMotionEvent(e);
        }
    }

    /* ---------- Tastatur ---------- */

    @Override
    public boolean dispatchKeyEvent(KeyEvent e) {
        int code = e.getKeyCode();
        // Die Zurück-Taste selbst behandeln: GameActivity würde sie sonst schlucken.
        if (code == KeyEvent.KEYCODE_BACK) {
            if (e.getAction() == KeyEvent.ACTION_UP && !e.isCanceled()) {
                getOnBackPressedDispatcher().onBackPressed();
            }
            return true;
        }
        if (code == KeyEvent.KEYCODE_VOLUME_UP
                || code == KeyEvent.KEYCODE_VOLUME_DOWN || code == KeyEvent.KEYCODE_VOLUME_MUTE) {
            return super.dispatchKeyEvent(e);
        }
        // Steuertasten und Kürzel direkt weitergeben; Buchstaben landen im Eingabefeld.
        boolean special = e.isCtrlPressed() || e.isMetaPressed()
                || (code >= KeyEvent.KEYCODE_DPAD_UP && code <= KeyEvent.KEYCODE_DPAD_RIGHT)
                || code == KeyEvent.KEYCODE_TAB || code == KeyEvent.KEYCODE_ESCAPE
                || code == KeyEvent.KEYCODE_FORWARD_DEL || code == KeyEvent.KEYCODE_MOVE_HOME
                || code == KeyEvent.KEYCODE_MOVE_END || code == KeyEvent.KEYCODE_PAGE_UP
                || code == KeyEvent.KEYCODE_PAGE_DOWN
                || (code >= KeyEvent.KEYCODE_F1 && code <= KeyEvent.KEYCODE_F12);
        if (special) {
            nativeKey(code, e.getMetaState(), e.getAction() == KeyEvent.ACTION_DOWN);
            return true;
        }
        return keyboard.dispatchKeyEvent(e);
    }

    public void showKeyboard() {
        runOnUiThread(() -> keyboard.open());
    }

    public void hideKeyboard() {
        runOnUiThread(() -> keyboard.close());
    }

    public void resetKeyboard() {
        runOnUiThread(() -> keyboard.reset());
    }

    /* ---------- Zwischenablage, Farben ---------- */

    public void setClipboard(String text) {
        runOnUiThread(() -> ((ClipboardManager) getSystemService(CLIPBOARD_SERVICE))
                .setPrimaryClip(ClipData.newPlainText("Project Notes", text)));
    }

    public String getClipboard() {
        ClipData clip = ((ClipboardManager) getSystemService(CLIPBOARD_SERVICE)).getPrimaryClip();
        if (clip == null || clip.getItemCount() == 0) {
            return "";
        }
        CharSequence text = clip.getItemAt(0).coerceToText(this);
        return text == null ? "" : text.toString();
    }

    /** Bild aus der Zwischenablage als Datei im Zwischenspeicher, sonst "". */
    public String getClipboardImage() {
        try {
            ClipData clip = ((ClipboardManager) getSystemService(CLIPBOARD_SERVICE)).getPrimaryClip();
            if (clip == null || clip.getItemCount() == 0) {
                return "";
            }
            Uri uri = clip.getItemAt(0).getUri();
            if (uri == null) {
                return "";
            }
            String type = getContentResolver().getType(uri);
            return type != null && type.startsWith("image/") ? copyToCache(uri, 0, "picked") : "";
        } catch (Exception e) {
            return "";
        }
    }

    public boolean isSystemDark() {
        int mode = getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK;
        return mode == Configuration.UI_MODE_NIGHT_YES;
    }

    /** Farbe der Ränder und der Systemsymbole an das Thema der App anpassen. */
    public void setDark(boolean on) {
        runOnUiThread(() -> {
            dark = on;
            content.setBackgroundColor(on ? 0xff1c1c1e : BACKGROUND);
            WindowCompat.getInsetsController(getWindow(), content).setAppearanceLightStatusBars(!on);
            WindowCompat.getInsetsController(getWindow(), content).setAppearanceLightNavigationBars(!on);
        });
    }

    public void leave() {
        runOnUiThread(() -> moveTaskToBack(true));
    }

    public void setFullscreen(boolean on) {
        runOnUiThread(() -> {
            if (on) {
                WindowCompat.getInsetsController(getWindow(), content).hide(WindowInsetsCompat.Type.systemBars());
            } else {
                WindowCompat.getInsetsController(getWindow(), content).show(WindowInsetsCompat.Type.systemBars());
            }
        });
    }

    /* ---------- Berechtigungen ---------- */

    public boolean requestMicrophone() {
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
            return true;
        }
        runOnUiThread(() -> requestPermissions(new String[]{Manifest.permission.RECORD_AUDIO}, PERMISSION_MIC));
        return false;
    }

    /** Darf die App Ordner wie Nextcloud oder Syncthing lesen? Wenn nicht: Einstellungen öffnen. */
    public boolean requestAllFiles() {
        if (Build.VERSION.SDK_INT >= 30) {
            if (Environment.isExternalStorageManager()) {
                return true;
            }
            runOnUiThread(() -> {
                try {
                    startActivity(new Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                            Uri.parse("package:" + getPackageName())));
                } catch (ActivityNotFoundException e) {
                    startActivity(new Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION));
                }
            });
            return false;
        }
        if (checkSelfPermission(Manifest.permission.WRITE_EXTERNAL_STORAGE) == PackageManager.PERMISSION_GRANTED) {
            return true;
        }
        runOnUiThread(() -> requestPermissions(new String[]{Manifest.permission.WRITE_EXTERNAL_STORAGE}, 2));
        return false;
    }

    /* ---------- Dateien ---------- */

    // Anfragekennung von Rust in den unteren Bits, Art der Anfrage darüber.
    private static final int KIND_OPEN = 1 << 12;
    private static final int KIND_FOLDER = 2 << 12;
    private static final int KIND_SAVE = 3 << 12;
    private final java.util.Map<Integer, String> saving = new java.util.HashMap<>();

    public void pickFiles(int request, boolean multiple, String mime) {
        runOnUiThread(() -> {
            Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE);
            i.setType(mime.isEmpty() ? "*/*" : mime);
            i.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, multiple);
            launch(i, KIND_OPEN | request, request);
        });
    }

    public void pickFolder(int request) {
        runOnUiThread(() -> launch(new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE), KIND_FOLDER | request, request));
    }

    /** Fertige Datei an einem Ort speichern, den man selbst wählt. */
    public void saveAs(String path, String name) {
        runOnUiThread(() -> {
            int request = (saving.size() + 1) & 0xfff;
            saving.put(request, path);
            Intent i = new Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE);
            i.setType(mimeOf(name));
            i.putExtra(Intent.EXTRA_TITLE, name);
            launch(i, KIND_SAVE | request, request);
        });
    }

    private void launch(Intent intent, int code, int request) {
        try {
            startActivityForResult(intent, code);
        } catch (ActivityNotFoundException e) {
            nativeFiles(request, new String[0]);
        }
    }

    @Override
    protected void onActivityResult(int code, int result, Intent data) {
        super.onActivityResult(code, result, data);
        int kind = code & 0xf000;
        int request = code & 0xfff;
        List<Uri> uris = new ArrayList<>();
        if (result == Activity.RESULT_OK && data != null) {
            ClipData many = data.getClipData();
            if (many != null) {
                for (int i = 0; i < many.getItemCount(); i++) {
                    uris.add(many.getItemAt(i).getUri());
                }
            } else if (data.getData() != null) {
                uris.add(data.getData());
            }
        }
        if (kind == KIND_OPEN) {
            // Kopieren kann dauern (z. B. aus der Cloud): nicht im Haupt-Thread.
            new Thread(() -> {
                List<String> paths = new ArrayList<>();
                for (int i = 0; i < uris.size(); i++) {
                    try {
                        paths.add(copyToCache(uris.get(i), i, "picked"));
                    } catch (Exception e) {
                        android.util.Log.w("pn", "Datei nicht lesbar", e);
                    }
                }
                nativeFiles(request, paths.toArray(new String[0]));
            }).start();
        } else if (kind == KIND_FOLDER) {
            String path = uris.isEmpty() ? null : pathOfTree(uris.get(0));
            nativeFiles(request, path == null ? new String[0] : new String[]{path});
        } else if (kind == KIND_SAVE) {
            String source = saving.remove(request);
            if (source != null && !uris.isEmpty()) {
                new Thread(() -> {
                    try (InputStream in = new FileInputStream(source);
                         OutputStream out = getContentResolver().openOutputStream(uris.get(0))) {
                        copy(in, out);
                        new File(source).delete();
                    } catch (Exception e) {
                        android.util.Log.w("pn", "Speichern fehlgeschlagen", e);
                        runOnUiThread(() -> android.widget.Toast.makeText(this, "Speichern fehlgeschlagen",
                                android.widget.Toast.LENGTH_LONG).show());
                    }
                }).start();
            }
        }
    }

    private static void copy(InputStream in, OutputStream out) throws java.io.IOException {
        byte[] buffer = new byte[1 << 16];
        for (int n; (n = in.read(buffer)) > 0; ) {
            out.write(buffer, 0, n);
        }
    }

    private String copyToCache(Uri uri, int index, String folder) throws java.io.IOException {
        String name = null;
        try (Cursor c = getContentResolver().query(uri, new String[]{OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (c != null && c.moveToFirst()) {
                name = c.getString(0);
            }
        }
        if (name == null || name.isEmpty()) {
            name = "Datei";
            String ext = MimeTypeMap.getSingleton().getExtensionFromMimeType(getContentResolver().getType(uri));
            if (ext != null) {
                name += "." + ext;
            }
        }
        name = name.replace('/', '_');
        File dir = new File(getCacheDir(), folder + "/" + System.nanoTime() + "-" + index);
        if (!dir.mkdirs()) {
            throw new java.io.IOException("Ordner");
        }
        File target = new File(dir, name);
        try (InputStream in = getContentResolver().openInputStream(uri); OutputStream out = new FileOutputStream(target)) {
            copy(in, out);
        }
        return target.getAbsolutePath();
    }

    /** Aus der Ordnerauswahl einen echten Pfad machen; nur so kann der Kern darin arbeiten. */
    private String pathOfTree(Uri tree) {
        if (!"com.android.externalstorage.documents".equals(tree.getAuthority())) {
            runOnUiThread(() -> android.widget.Toast.makeText(this,
                    "Bitte einen Ordner im Gerätespeicher wählen.", android.widget.Toast.LENGTH_LONG).show());
            return null;
        }
        String[] id = DocumentsContract.getTreeDocumentId(tree).split(":", 2);
        String base = "primary".equals(id[0]) ? Environment.getExternalStorageDirectory().getAbsolutePath()
                : "/storage/" + id[0];
        return id.length < 2 || id[1].isEmpty() ? base : base + "/" + id[1];
    }

    private static String mimeOf(String name) {
        int dot = name.lastIndexOf('.');
        String ext = dot < 0 ? "" : name.substring(dot + 1).toLowerCase(java.util.Locale.ROOT);
        String mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext);
        return mime != null ? mime : "application/octet-stream";
    }

    /** Anlage oder Link in der passenden App öffnen; "" wenn es geklappt hat. */
    public String open(String target) {
        try {
            Intent i = new Intent(Intent.ACTION_VIEW);
            if (target.startsWith("/")) {
                File file = new File(target);
                Uri uri = FileProvider.getUriForFile(this, getPackageName() + ".files", file);
                i.setDataAndType(uri, mimeOf(file.getName()));
                i.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            } else {
                i.setData(Uri.parse(target));
            }
            startActivity(i);
            return "";
        } catch (ActivityNotFoundException e) {
            return "Keine App kann das öffnen.";
        } catch (Exception e) {
            return String.valueOf(e.getMessage());
        }
    }
}
