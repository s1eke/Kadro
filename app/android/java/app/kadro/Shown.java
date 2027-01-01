package app.kadro;

import android.app.Activity;
import android.graphics.Bitmap;
import android.media.MediaPlayer;
import android.os.Handler;
import android.os.Looper;
import android.view.TextureView;
import android.view.View;
import android.view.ViewGroup;
import java.util.concurrent.Future;
import java.util.concurrent.FutureTask;

/** What a film shows right now ({@code android/shown.rs}). */
public final class Shown {
    private Shown() {}

    /**
     * Has the interface's thread take the picture shown by the player that has one of these addresses. That comes
     * before all that is asked of the interface from now on, such as to end the player. The picture is as large as the
     * film, but at most so many pixels wide if that is not 0, and {@code null} where there is none.
     */
    public static Future<Bitmap> picture(Activity front, String[] sources, int most) {
        FutureTask<Bitmap> picture = new FutureTask<>(() -> take(front, sources, most));
        new Handler(Looper.getMainLooper()).post(picture);
        return picture;
    }

    private static Bitmap take(Activity front, String[] sources, int most) {
        for (String source : sources) {
            ViewGroup video = Facts.video(front, source);
            MediaPlayer player = Facts.player(front, source);
            if (video == null || player == null) continue;
            int wide, high;
            try {
                wide = player.getVideoWidth();
                high = player.getVideoHeight();
            } catch (IllegalStateException e) {
                return null;
            }
            for (int at = 0; at < video.getChildCount(); at++) {
                View view = video.getChildAt(at);
                if (!(view instanceof TextureView) || wide <= 0 || high <= 0) continue;
                // The texture holds the film's own pixels, however large it is shown.
                int width = most > 0 ? Math.min(most, wide) : wide;
                return ((TextureView) view).getBitmap(width, Math.max(1, Math.round((float) width * high / wide)));
            }
        }
        return null;
    }
}
