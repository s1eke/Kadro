package app.kadro;

import android.media.MediaDataSource;

/** A film that is here as a whole ({@code android/stills.rs}). */
public final class Bytes extends MediaDataSource {
    private final byte[] bytes;

    public Bytes(byte[] bytes) {
        this.bytes = bytes;
    }

    @Override
    public int readAt(long position, byte[] into, int offset, int size) {
        if (position >= bytes.length) return -1;
        int read = (int) Math.min(size, bytes.length - position);
        System.arraycopy(bytes, (int) position, into, offset, read);
        return read;
    }

    @Override
    public long getSize() {
        return bytes.length;
    }

    @Override
    public void close() {}
}
