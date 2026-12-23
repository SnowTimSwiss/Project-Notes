package ch.tim.projectnotes;

import android.content.Context;
import android.text.Editable;
import android.text.InputType;
import android.text.Selection;
import android.text.TextWatcher;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.widget.EditText;

/**
 * Unsichtbares Eingabefeld für die Bildschirmtastatur. Es kennt den eigentlichen Text nicht,
 * sondern meldet nur, was sich ändert: Marke bewegen, löschen, einfügen. So funktionieren
 * Autokorrektur, Wischen und chinesische, japanische und koreanische Tastaturen.
 */
final class KeyboardView extends EditText {
    interface Listener {
        /** Zeichen (Codepunkte) nach rechts bewegen, davor löschen, dann einfügen. */
        void onText(int move, int delete, String insert);
    }

    // Vorlauf, damit die Löschtaste auch dann etwas zu löschen hat, wenn noch nichts getippt ist.
    private static final String LEAD = "\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n";

    private final Listener listener;
    private String known = LEAD;
    private int cursor = LEAD.length();
    private boolean quiet;

    KeyboardView(Context context, Listener listener) {
        super(context);
        this.listener = listener;
        setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_MULTI_LINE
                | InputType.TYPE_TEXT_FLAG_AUTO_CORRECT | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES);
        setImeOptions(EditorInfo.IME_FLAG_NO_EXTRACT_UI | EditorInfo.IME_FLAG_NO_FULLSCREEN);
        setBackground(null);
        setAlpha(0f);
        setCursorVisible(false);
        reset();
        addTextChangedListener(new TextWatcher() {
            @Override
            public void beforeTextChanged(CharSequence s, int start, int count, int after) {
            }

            @Override
            public void onTextChanged(CharSequence s, int start, int before, int count) {
            }

            @Override
            public void afterTextChanged(Editable s) {
                if (!quiet) {
                    changed(s.toString());
                }
            }
        });
    }

    private static int points(String s, int from, int to) {
        return from <= to ? s.codePointCount(from, to) : -s.codePointCount(to, from);
    }

    private void changed(String now) {
        int limit = Math.min(known.length(), now.length());
        int head = 0;
        while (head < limit && known.charAt(head) == now.charAt(head)) {
            head++;
        }
        int tail = 0;
        while (tail < limit - head && known.charAt(known.length() - 1 - tail) == now.charAt(now.length() - 1 - tail)) {
            tail++;
        }
        // Ersatzpaare (Emoji) nicht zerschneiden.
        if (head > 0 && Character.isHighSurrogate(known.charAt(head - 1))) {
            head--;
        }
        if (tail > 0 && Character.isLowSurrogate(known.charAt(known.length() - tail))) {
            tail--;
        }
        int end = known.length() - tail;
        String insert = now.substring(head, now.length() - tail);
        if (end != head || !insert.isEmpty()) {
            listener.onText(points(known, cursor, end), points(known, head, end), insert);
            cursor = now.length() - tail;
        }
        known = now;
        if (now.length() < 4) {
            post(this::reset);
        }
    }

    @Override
    protected void onSelectionChanged(int start, int end) {
        super.onSelectionChanged(start, end);
        // Marke mit der Leertaste verschoben (Text unverändert).
        if (listener != null && !quiet && start == end && getText() != null && getText().toString().equals(known)
                && start != cursor && start >= 0 && start <= known.length()) {
            listener.onText(points(known, cursor, start), 0, "");
            cursor = start;
        }
    }

    /** Neu anfangen, weil die Marke in der App woanders steht. */
    void reset() {
        quiet = true;
        setText(LEAD);
        Selection.setSelection(getText(), LEAD.length());
        known = LEAD;
        cursor = LEAD.length();
        quiet = false;
        InputMethodManager imm = (InputMethodManager) getContext().getSystemService(Context.INPUT_METHOD_SERVICE);
        if (imm != null && hasFocus()) {
            imm.restartInput(this);
        }
    }

    void open() {
        requestFocus();
        InputMethodManager imm = (InputMethodManager) getContext().getSystemService(Context.INPUT_METHOD_SERVICE);
        if (imm != null) {
            imm.showSoftInput(this, 0);
        }
    }

    void close() {
        InputMethodManager imm = (InputMethodManager) getContext().getSystemService(Context.INPUT_METHOD_SERVICE);
        if (imm != null) {
            imm.hideSoftInputFromWindow(getWindowToken(), 0);
        }
    }
}
