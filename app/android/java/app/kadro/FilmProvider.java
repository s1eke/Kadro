package app.kadro;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.net.Uri;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.ParcelFileDescriptor;
import android.os.ProxyFileDescriptorCallback;
import android.os.storage.StorageManager;
import android.system.ErrnoException;
import android.system.OsConstants;
import java.io.FileNotFoundException;
import java.io.IOException;

/**
 * Hands the films that Kadro's core fetches from the network to the system's player as files, and those on this device
 * whose wrapping or sounds it does not know: the core gives them others as they are read.
 *
 * <p>Given an address on the network, the player keeps a cache of its own in front of the core's and, after every seek,
 * waits until that holds some seconds. A file it plays as the bytes come.
 *
 * <p>The addresses are {@code content://app.kadro.player.films/12} for the player and {@code …/12/look} for pictures
 * ({@code android/films.rs} makes and reads them, and has the native methods). Nobody but Kadro can ask for them.
 */
public final class FilmProvider extends ContentProvider {
    /** Created by the system, from the manifest. */
    public FilmProvider() {}

    /** Opens a film the core plays, by the path of its address. Gives its handle, or 0 if there is no such film. */
    private static native long open(String path);

    private static native long size(long film);

    /** Waits for {@code size} bytes. Tells how many there were, or -1 when they will not come. */
    private static native int read(long film, long offset, int size, byte[] into);

    private static native void close(long film);

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        String path = uri.getPath();
        long film = path == null ? 0 : open(path);
        if (film == 0) throw new FileNotFoundException(uri.toString());
        // A read may wait for the network: each film has a thread to do so.
        HandlerThread thread = new HandlerThread("kadro-film");
        thread.start();
        try {
            StorageManager storage = getContext().getSystemService(StorageManager.class);
            return storage.openProxyFileDescriptor(
                    ParcelFileDescriptor.MODE_READ_ONLY, new Film(film, thread), new Handler(thread.getLooper()));
        } catch (IOException | RuntimeException e) {
            thread.quit();
            close(film);
            FileNotFoundException failed = new FileNotFoundException(uri.toString());
            failed.initCause(e);
            throw failed;
        }
    }

    private static final class Film extends ProxyFileDescriptorCallback {
        private final long film;
        private final HandlerThread thread;

        Film(long film, HandlerThread thread) {
            this.film = film;
            this.thread = thread;
        }

        @Override
        public long onGetSize() {
            return size(film);
        }

        @Override
        public int onRead(long offset, int size, byte[] data) throws ErrnoException {
            int filled = read(film, offset, size, data);
            if (filled < 0) throw new ErrnoException("read", OsConstants.EIO);
            return filled;
        }

        @Override
        public void onRelease() {
            close(film);
            thread.quitSafely();
        }
    }

    // It has files only.

    @Override
    public String getType(Uri uri) {
        return null;
    }

    @Override
    public Cursor query(Uri uri, String[] columns, String condition, String[] values, String order) {
        return null;
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        throw new UnsupportedOperationException();
    }

    @Override
    public int update(Uri uri, ContentValues values, String condition, String[] conditionValues) {
        throw new UnsupportedOperationException();
    }

    @Override
    public int delete(Uri uri, String condition, String[] values) {
        throw new UnsupportedOperationException();
    }
}
