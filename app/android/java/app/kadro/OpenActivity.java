package app.kadro;

import android.app.Activity;
import android.content.ClipData;
import android.content.ContentResolver;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/**
 * Takes the videos other apps open with Kadro or share to it, brings Kadro itself to the front and tells it
 * ({@link #given}), which asks for them ({@link #take}, called by {@code android.rs}).
 *
 * <p>NSH's own activity could take them too, but it copies each into the app first and leaves out those over 256 MB.
 * Films are played from where they are.
 *
 * <p>It has a task of its own, which ends with it ({@code taskAffinity} in {@code nsh.json}). In Kadro's the system would
 * take the same film a second time for a wish to see Kadro again, and not tell; nor would Kadro stand among the recent
 * apps when a film started it.
 */
public final class OpenActivity extends Activity {
    /** More than anyone shares at once. */
    private static final int MOST = 500;

    /** What Kadro plays from by itself. */
    private static final List<String> NETWORK = Arrays.asList("http", "https", "smb", "nfs");

    private static final List<String> TAKEN = new ArrayList<>();

    /** Created by the system, from the manifest. */
    public OpenActivity() {}

    /**
     * The addresses that came since the last call.
     *
     * @return {@code content:} addresses, and those of {@link #NETWORK}
     */
    public static String[] take() {
        synchronized (TAKEN) {
            String[] taken = TAKEN.toArray(new String[0]);
            TAKEN.clear();
            return taken;
        }
    }

    /**
     * Whether there is something to take.
     *
     * @return {@code true} until Kadro took what other apps opened with it
     */
    public static boolean isGiven() {
        synchronized (TAKEN) {
            return !TAKEN.isEmpty();
        }
    }

    /** There is something to take. {@code android.rs} hears it once Kadro runs. */
    private static native void given();

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        Intent intent = getIntent();
        boolean again = state != null || (intent.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0;
        List<Uri> found = again ? new ArrayList<>() : addresses(intent);
        synchronized (TAKEN) {
            for (Uri uri : found) TAKEN.add(uri.toString());
        }
        show(found);
        if (!found.isEmpty()) {
            try {
                given();
            } catch (UnsatisfiedLinkError e) {
                // Kadro has yet to start, and looks for itself then.
            }
        }
        finish();
    }

    /** What an intent of any app carries. Kadro's own files are none of that app's business. */
    private List<Uri> addresses(Intent intent) {
        List<Uri> given = new ArrayList<>();
        if (Intent.ACTION_VIEW.equals(intent.getAction())) {
            given.add(intent.getData());
        } else if (Intent.ACTION_SEND.equals(intent.getAction())) {
            given.add(streamOf(intent));
        } else if (Intent.ACTION_SEND_MULTIPLE.equals(intent.getAction())) {
            List<Uri> streams = streamsOf(intent);
            if (streams != null) given.addAll(streams);
        }
        List<Uri> found = new ArrayList<>();
        for (Uri uri : given) {
            if (uri == null || uri.getScheme() == null || found.size() == MOST) continue;
            String scheme = uri.getScheme();
            String owner = String.valueOf(uri.getAuthority());
            boolean file = ContentResolver.SCHEME_CONTENT.equals(scheme) && !owner.startsWith(getPackageName());
            if (file || NETWORK.contains(scheme)) found.add(uri);
        }
        return found;
    }

    /** Brings Kadro to the front, with the leave to read what was given: it lasts as long as the activity that has it. */
    private void show(List<Uri> found) {
        Intent launcher = getPackageManager().getLaunchIntentForPackage(getPackageName());
        if (launcher == null) return;
        // What the icon of the app sends, and nothing more: that one names the package too, and the system would take the
        // icon for a wish to have a second app on top of this one. The app that runs is told, and what covers it goes.
        Intent main = Intent.makeMainActivity(launcher.getComponent())
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP);
        ClipData clip = null;
        for (Uri uri : found) {
            if (!ContentResolver.SCHEME_CONTENT.equals(uri.getScheme())) continue;
            if (clip == null) clip = ClipData.newRawUri(null, uri);
            else clip.addItem(new ClipData.Item(uri));
        }
        if (clip == null) {
            startActivity(main);
            return;
        }
        Intent granting = new Intent(main).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        granting.setClipData(clip);
        try {
            startActivity(granting);
        } catch (SecurityException e) {
            // Whoever opened it gave no leave of its own: everyone may read it, or nobody.
            startActivity(main);
        }
    }

    @SuppressWarnings("deprecation")
    private static Uri streamOf(Intent intent) {
        return Build.VERSION.SDK_INT >= 33
                ? intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri.class)
                : (Uri) intent.getParcelableExtra(Intent.EXTRA_STREAM);
    }

    @SuppressWarnings("deprecation")
    private static List<Uri> streamsOf(Intent intent) {
        return Build.VERSION.SDK_INT >= 33
                ? intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri.class)
                : intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM);
    }
}
