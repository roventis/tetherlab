package com.roventis.tetherlab;

import android.app.NativeActivity;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.view.View;
import android.view.Window;
import android.graphics.Color;
import android.provider.Settings;

import java.io.File;

/** Real dex entry point (Slint official Android pattern). The Rust
 *  cdylib named by android.app.lib_name provides ANativeActivity_onCreate.
 *  Also hosts the in-app update installer hand-off called from Rust via
 *  JNI: verified APK -> content URI (UpdateFileProvider) -> package
 *  installer intent. Android requires the user to tap Install for
 *  sideloaded updates; silent install is not possible. */
public class MainActivity extends NativeActivity {
    private static volatile MainActivity instance;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        // Safe areas: do NOT draw edge-to-edge under the phone status /
        // gesture bars (targetSdk 35 defaults to edge-to-edge, which put
        // the header under the clock/icons and bottom nav under the
        // gesture bar). System bars get the dark theme colour.
        Window window = getWindow();
        window.setStatusBarColor(Color.parseColor("#090d16"));
        window.setNavigationBarColor(Color.parseColor("#111827"));
        View decor = window.getDecorView();
        decor.setFitsSystemWindows(true);
        decor.setSystemUiVisibility(0);
        super.onCreate(savedInstanceState);
        instance = this;
    }

    /** True when Android will let this app request package installs. */
    public static boolean canInstallPackages() {
        MainActivity activity = instance;
        if (activity == null) {
            return false;
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            return activity.getPackageManager().canRequestPackageInstalls();
        }
        return true;
    }

    /** Open the "install unknown apps" settings screen for this app. */
    public static void openInstallSettings() {
        MainActivity activity = instance;
        if (activity == null) {
            return;
        }
        try {
            Intent intent = new Intent(
                    Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                    Uri.parse("package:" + activity.getPackageName()));
            intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            activity.startActivity(intent);
        } catch (Exception ignored) {
            try {
                Intent fallback = new Intent(Settings.ACTION_SECURITY_SETTINGS);
                fallback.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                activity.startActivity(fallback);
            } catch (Exception ignoredAgain) {
                // UI keeps the guidance text; user can open Settings manually.
            }
        }
    }

    /**
     * Launch the package installer for a verified APK in app-private
     * storage. Returns 0 = installer launched, 1 = install permission
     * needed (settings opened), 2 = error.
     */
    public static int installApk(String path) {
        MainActivity activity = instance;
        if (activity == null || path == null) {
            return 2;
        }
        File apk = new File(path);
        if (!apk.isFile()) {
            return 2;
        }
        if (!canInstallPackages()) {
            openInstallSettings();
            return 1;
        }
        try {
            Uri uri = UpdateFileProvider.uriForApk(apk);
            Intent intent = new Intent(Intent.ACTION_VIEW);
            intent.setDataAndType(uri, "application/vnd.android.package-archive");
            intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION
                    | Intent.FLAG_ACTIVITY_NEW_TASK);
            activity.grantUriPermission(
                    "com.android.packageinstaller", uri,
                    Intent.FLAG_GRANT_READ_URI_PERMISSION);
            try {
                activity.grantUriPermission(
                        "com.google.android.packageinstaller", uri,
                        Intent.FLAG_GRANT_READ_URI_PERMISSION);
            } catch (Exception ignored) {
                // AOSP installer grant above is the one that matters.
            }
            activity.startActivity(intent);
            return 0;
        } catch (Exception e) {
            return 2;
        }
    }
}
