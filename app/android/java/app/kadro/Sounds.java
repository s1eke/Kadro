package app.kadro;

import android.app.Activity;
import android.content.Context;
import android.media.MediaCodecList;
import android.media.MediaExtractor;
import android.media.MediaFormat;
import android.media.MediaPlayer;
import android.net.Uri;
import java.io.IOException;
import java.util.ArrayList;
import java.util.List;

/** The sounds of a film, and the choice between them ({@code android/sounds.rs}). */
public final class Sounds {
    private Sounds() {}

    /**
     * The sounds of the film at an address, five texts for each: its type, its channels, its samples a second, its
     * language, and the decoder the system has for it. {@code null} stands for what is not known. The player has the
     * same ones in the same order: both leave out what the system has no name for.
     */
    public static String[] of(Context context, String address) throws IOException {
        List<String> sounds = new ArrayList<>();
        MediaExtractor film = new MediaExtractor();
        try {
            film.setDataSource(context, Uri.parse(address), null);
            for (int track = 0; track < film.getTrackCount(); track++) {
                MediaFormat format = film.getTrackFormat(track);
                String type = format.getString(MediaFormat.KEY_MIME);
                if (type == null || !type.startsWith("audio/")) continue;
                sounds.add(type);
                sounds.add(Facts.number(format, MediaFormat.KEY_CHANNEL_COUNT));
                sounds.add(Facts.number(format, MediaFormat.KEY_SAMPLE_RATE));
                sounds.add(format.getString(MediaFormat.KEY_LANGUAGE));
                sounds.add(Facts.decoder(type));
            }
        } finally {
            film.release();
        }
        return sounds.toArray(new String[0]);
    }

    /** The number of the sound that the player that shows {@code source} plays, or -1. On the interface's thread. */
    public static int playing(Activity front, String source) {
        MediaPlayer player = Facts.player(front, source);
        if (player == null) return -1;
        try {
            int plays = player.getSelectedTrack(MediaPlayer.TrackInfo.MEDIA_TRACK_TYPE_AUDIO);
            return tracks(player).indexOf(plays);
        } catch (RuntimeException e) {
            // It has not opened the film yet.
            return -1;
        }
    }

    /**
     * Has the player that shows {@code source} play its sound with this number. Whether it does: not before it has
     * opened the film. On the interface's thread.
     */
    public static boolean choose(Activity front, String source, int number) {
        MediaPlayer player = Facts.player(front, source);
        if (player == null) return false;
        try {
            int track = tracks(player).get(number);
            if (player.getSelectedTrack(MediaPlayer.TrackInfo.MEDIA_TRACK_TYPE_AUDIO) != track) {
                player.selectTrack(track);
            }
            return true;
        } catch (RuntimeException e) {
            return false;
        }
    }

    /** What the player calls its sounds, in their order. */
    private static List<Integer> tracks(MediaPlayer player) {
        List<Integer> sounds = new ArrayList<>();
        MediaPlayer.TrackInfo[] tracks = player.getTrackInfo();
        for (int track = 0; track < tracks.length; track++) {
            if (tracks[track].getTrackType() == MediaPlayer.TrackInfo.MEDIA_TRACK_TYPE_AUDIO) sounds.add(track);
        }
        return sounds;
    }
}
