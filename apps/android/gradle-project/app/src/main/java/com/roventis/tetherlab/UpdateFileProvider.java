package com.roventis.tetherlab;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;

import java.io.File;
import java.io.FileNotFoundException;

/**
 * Minimal FileProvider-pattern content provider (no AndroidX dependency
 * in this hand-packaged build): serves ONLY the verified update APK
 * from app-private storage to the package installer through a content
 * URI with FLAG_GRANT_READ_URI_PERMISSION. Not exported; the installer
 * gets a temporary per-URI read grant.
 */
public class UpdateFileProvider extends ContentProvider {
    public static final String AUTHORITY = "com.roventis.tetherlab.fileprovider";

    /** Absolute path of the APK most recently handed to the installer. */
    static volatile String pendingApkPath;

    public static Uri uriForApk(File apk) {
        pendingApkPath = apk.getAbsolutePath();
        return new Uri.Builder()
                .scheme("content")
                .authority(AUTHORITY)
                .appendPath("updates")
                .appendPath(apk.getName())
                .build();
    }

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        if (!"r".equals(mode)) {
            throw new FileNotFoundException("read-only");
        }
        String name = uri.getLastPathSegment();
        if (name == null || name.contains("/") || name.contains("..")
                || !name.endsWith(".apk")) {
            throw new FileNotFoundException("invalid update file");
        }
        File file = null;
        String pending = pendingApkPath;
        if (pending != null && new File(pending).getName().equals(name)) {
            file = new File(pending);
        } else if (getContext() != null) {
            // Fallback if our process was restarted: Rust downloads into
            // <files>/updates/, which is getFilesDir()/updates here.
            file = new File(new File(getContext().getFilesDir(), "updates"), name);
        }
        if (file == null || !file.isFile()) {
            throw new FileNotFoundException("update file not found");
        }
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override
    public String getType(Uri uri) {
        return "application/vnd.android.package-archive";
    }

    @Override
    public Cursor query(Uri uri, String[] projection, String selection,
                        String[] selectionArgs, String sortOrder) {
        return null;
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        return null;
    }

    @Override
    public int delete(Uri uri, String selection, String[] selectionArgs) {
        return 0;
    }

    @Override
    public int update(Uri uri, ContentValues values, String selection,
                      String[] selectionArgs) {
        return 0;
    }
}
