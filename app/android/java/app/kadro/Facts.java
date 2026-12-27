package app.kadro;

import android.app.Activity;
import android.content.Context;
import android.media.MediaCodecInfo;
import android.media.MediaCodecList;
import android.media.MediaExtractor;
import android.media.MediaFormat;
import android.media.MediaPlayer;
import android.net.Uri;
import android.os.Build;
import android.os.PersistableBundle;
import android.view.View;
import android.view.ViewGroup;
import java.io.IOException;
import java.lang.reflect.Field;
import java.util.Locale;

/** What a film is and what decodes it, for the panel that tells ({@code android/facts.rs}). */
public final class Facts {
    private Facts() {}

    /**
     * What the film at an address says of itself: its picture's type, profile, width, height, frames a second and
     * transfer function, its sound's type, channels and samples a second, then the decoder the system takes for such a
     * picture and whether that is hardware. What is not known is {@code null}.
     */
    public static String[] film(Context context, String address) throws IOException {
        String[] facts = new String[11];
        MediaExtractor film = new MediaExtractor();
        try {
            film.setDataSource(context, Uri.parse(address), null);
            for (int track = 0; track < film.getTrackCount(); track++) {
                MediaFormat format = film.getTrackFormat(track);
                String type = format.getString(MediaFormat.KEY_MIME);
                if (type == null) continue;
                if (type.startsWith("video/") && facts[0] == null) {
                    facts[0] = type;
                    facts[1] = number(format, MediaFormat.KEY_PROFILE);
                    facts[2] = number(format, MediaFormat.KEY_WIDTH);
                    facts[3] = number(format, MediaFormat.KEY_HEIGHT);
                    facts[4] = number(format, MediaFormat.KEY_FRAME_RATE);
                    facts[5] = number(format, MediaFormat.KEY_COLOR_TRANSFER);
                    facts[9] = new MediaCodecList(MediaCodecList.REGULAR_CODECS).findDecoderForFormat(format);
                    facts[10] = hardware(facts[9]);
                } else if (type.startsWith("audio/") && facts[6] == null) {
                    facts[6] = type;
                    facts[7] = number(format, MediaFormat.KEY_CHANNEL_COUNT);
                    facts[8] = number(format, MediaFormat.KEY_SAMPLE_RATE);
                }
            }
        } finally {
            film.release();
        }
        return facts;
    }

    /**
     * What the player that shows {@code source} says of its work: the decoder it took, whether that is hardware, how
     * many frames there were and how many it left out. {@code null} when it does not say. On the interface's thread.
     */
    public static String[] player(Activity front, String source) {
        MediaPlayer player = front == null ? null : find(front.getWindow().getDecorView(), source);
        if (player == null) return null;
        PersistableBundle told;
        try {
            told = player.getMetrics();
        } catch (IllegalStateException e) {
            return null;
        }
        if (told == null) return null;
        String decoder = told.getString(MediaPlayer.MetricsConstants.CODEC_VIDEO);
        return new String[] {
            decoder,
            hardware(decoder),
            count(told, MediaPlayer.MetricsConstants.FRAMES),
            count(told, MediaPlayer.MetricsConstants.FRAMES_DROPPED),
        };
    }

    /** NSH's {@code Video} keeps its player to itself. Without this the panel says less, and nothing else changes. */
    private static MediaPlayer find(View view, String source) {
        if (view.getClass().getName().equals("com.longbridge.nsh.VideoBox")) {
            try {
                if (source.equals(field(view, "source"))) return (MediaPlayer) field(view, "player");
            } catch (ReflectiveOperationException | ClassCastException e) {
                return null;
            }
        }
        if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup) view;
            for (int at = 0; at < group.getChildCount(); at++) {
                MediaPlayer found = find(group.getChildAt(at), source);
                if (found != null) return found;
            }
        }
        return null;
    }

    private static Object field(View view, String name) throws ReflectiveOperationException {
        Field field = view.getClass().getDeclaredField(name);
        field.setAccessible(true);
        return field.get(view);
    }

    /** Whether a decoder is hardware: {@code "true"}, {@code "false"}, or {@code null} for one that is not known. */
    private static String hardware(String decoder) {
        if (decoder == null) return null;
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
            String name = decoder.toLowerCase(Locale.ROOT);
            // What the platform brings along itself runs on the processor.
            return String.valueOf(!name.startsWith("omx.google.") && !name.startsWith("c2.android."));
        }
        for (MediaCodecInfo codec : new MediaCodecList(MediaCodecList.ALL_CODECS).getCodecInfos()) {
            if (codec.getName().equals(decoder)) return String.valueOf(codec.isHardwareAccelerated());
        }
        return null;
    }

    /** Some extractors tell a number as a {@code float}, others as an {@code int}. */
    private static String number(MediaFormat format, String key) {
        if (!format.containsKey(key)) return null;
        try {
            return String.valueOf(format.getInteger(key));
        } catch (ClassCastException e) {
            return String.valueOf(format.getFloat(key));
        }
    }

    private static String count(PersistableBundle told, String key) {
        return told.containsKey(key) ? String.valueOf(told.getLong(key)) : null;
    }
}
