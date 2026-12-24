package com.roventis.tetherlab;

import android.app.NativeActivity;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.view.View;
import android.view.Window;
import android.view.WindowInsets;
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

    // Safe-area insets in dp, read from Rust via JNI and applied as
    // top/bottom padding inside the Slint UI. v0.1.35 relied on
    // decor.setFitsSystemWindows(true); with targetSdk 35 Android 15/16
    // enforces edge-to-edge for NativeActivity surfaces and ignores
    // that, so the header still drew under the clock/5G/battery and
    // the bottom nav under the gesture bar (owner screenshot
    // 2026-12-23). Real WindowInsets -> UI padding works on every
    // Android version: API 30+ we force edge-to-edge ourselves and
    // pad by the measured insets; API <30 the system already insets
    // the window, so padding stays 0 (no double gap on old phones).
    private static volatile int safeTopDp = 0;
    private static volatile int safeBottomDp = 0;

    // Hardware/gesture back presses, counted here and consumed by
    // Rust (nav history stack decides: close dialog, previous page,
    // double-back exit). NativeActivity's default back finishes the
    // activity, so we intercept and never call super for back.
    private static volatile int pendingBackPresses = 0;

    public static int takeBackPresses() {
        int count = pendingBackPresses;
        pendingBackPresses = 0;
        return count;
    }

    /** Finish the activity (Rust decided back should exit). */
    public static void finishApp() {
        MainActivity activity = instance;
        if (activity != null) {
            activity.runOnUiThread(() -> activity.finish());
        }
    }

    @Override
    public void onBackPressed() {
        pendingBackPresses++;
    }

    public static int getSafeTopDp() { return safeTopDp; }
    public static int getSafeBottomDp() { return safeBottomDp; }

    // Google sign-in deep link (tetherlab://auth-callback?code=...),
    // captured here and polled/cleared from Rust via JNI. The PKCE
    // verifier never leaves Rust memory; no WebView is involved.
    private static volatile String pendingAuthCallback = null;

    private void captureAuthCallback(Intent intent) {
        try {
            if (intent != null && intent.getData() != null
                    && "tetherlab".equals(intent.getData().getScheme())
                    && "auth-callback".equals(intent.getData().getHost())) {
                pendingAuthCallback = intent.getData().toString();
            }
        } catch (Exception ignored) { }
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        captureAuthCallback(intent);
    }

    /** Return and clear the pending auth callback URL, or null. */
    public static String getAndClearAuthCallback() {
        String value = pendingAuthCallback;
        pendingAuthCallback = null;
        return value;
    }

    /** Open a URL in the system browser / Custom Tab handler. */
    public static boolean openUrl(String url) {
        MainActivity activity = instance;
        if (activity == null || url == null) {
            return false;
        }
        try {
            Intent intent = new Intent(Intent.ACTION_VIEW, Uri.parse(url));
            intent.addCategory(Intent.CATEGORY_BROWSABLE);
            activity.startActivity(intent);
            return true;
        } catch (Exception e) {
            return false;
        }
    }

    private int dimenDp(String name, int fallbackDp) {
        try {
            int id = getResources().getIdentifier(name, "dimen", "android");
            if (id != 0) {
                float density = getResources().getDisplayMetrics().density;
                return Math.round(getResources().getDimensionPixelSize(id) / density);
            }
        } catch (Exception ignored) { }
        return fallbackDp;
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        Window window = getWindow();
        window.setStatusBarColor(Color.parseColor("#131314"));
        window.setNavigationBarColor(Color.parseColor("#1e1f20"));
        if (Build.VERSION.SDK_INT >= 30) {
            // Fallbacks until the first insets dispatch (status bar is
            // taller on punch-hole phones; insets replace these).
            safeTopDp = Math.max(24, dimenDp("status_bar_height", 28));
            safeBottomDp = Math.max(16, dimenDp("navigation_bar_height", 24));
            window.setDecorFitsSystemWindows(false);
        }
        super.onCreate(savedInstanceState);
        instance = this;
        captureAuthCallback(getIntent());
        if (Build.VERSION.SDK_INT >= 30) {
            final float density = getResources().getDisplayMetrics().density;
            View decor = window.getDecorView();
            decor.setOnApplyWindowInsetsListener((view, insets) -> {
                android.graphics.Insets bars = insets.getInsets(
                        WindowInsets.Type.systemBars()
                                | WindowInsets.Type.displayCutout()
                                | WindowInsets.Type.ime());
                safeTopDp = Math.round(bars.top / density);
                safeBottomDp = Math.round(bars.bottom / density);
                return insets;
            });
            decor.requestApplyInsets();
        }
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
