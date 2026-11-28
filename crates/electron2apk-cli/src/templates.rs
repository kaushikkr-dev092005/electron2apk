pub fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn android_manifest(
    package_id: &str,
    app_name: &str,
    version_name: &str,
    version_code: u32,
) -> String {
    let esc_name = xml_escape(app_name);
    let esc_ver = xml_escape(version_name);
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android"
    package="{package_id}"
    android:versionCode="{version_code}"
    android:versionName="{esc_ver}">

    <uses-permission android:name="android.permission.INTERNET" />

    <application
        android:allowBackup="true"
        android:hardwareAccelerated="true"
        android:icon="@mipmap/ic_launcher"
        android:label="{esc_name}"
        android:theme="@style/Theme.Electron2Apk"
        android:usesCleartextTraffic="false">
        <activity
            android:name="dev.electron2apk.runtime.MainActivity"
            android:configChanges="orientation|screenSize|keyboardHidden|smallestScreenSize|screenLayout"
            android:exported="true"
            android:windowSoftInputMode="adjustResize">
            <intent-filter>
                <action android:name="android.intent.action.MAIN" />
                <category android:name="android.intent.category.LAUNCHER" />
            </intent-filter>
        </activity>
    </application>
</manifest>
"#
    )
}

pub fn styles_xml(bg_color: &str) -> String {
    let color = if bg_color.starts_with('#') && (bg_color.len() == 7 || bg_color.len() == 9) {
        bg_color
    } else {
        "#0b0e14"
    };
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<resources>
    <style name="Theme.Electron2Apk" parent="android:Theme.DeviceDefault.NoActionBar">
        <item name="android:windowBackground">@color/e2a_bg</item>
        <item name="android:statusBarColor">@color/e2a_bg</item>
        <item name="android:navigationBarColor">@color/e2a_bg</item>
    </style>
    <color name="e2a_bg">{color}</color>
</resources>
"#
    )
}

pub fn rust_bridge_java() -> &'static str {
    r#"package dev.electron2apk.runtime;

public final class RustBridge {
    static {
        System.loadLibrary("electron2apk_rt");
    }

    public static native String nativeInit(
        String filesDir,
        String cacheDir,
        String appDir,
        String mainScriptRel,
        String appName,
        String appVersion,
        String allowedCapsJson
    );

    public static native String nativeInvokeIpc(String channel, String argsJson);

    public static native void nativeSendIpc(String channel, String argsJson);

    public static native boolean nativeHasRendererEvents();

    public static native String nativeDrainRendererEvents();

    public static native String nativeGetTelemetry();
}
"#
}

pub fn native_adapters_java() -> &'static str {
    r#"package dev.electron2apk.runtime;

import android.content.Context;
import android.content.SharedPreferences;
import android.database.Cursor;
import android.database.sqlite.SQLiteDatabase;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.Base64;

import org.json.JSONArray;
import org.json.JSONObject;

import java.nio.charset.StandardCharsets;
import java.security.KeyStore;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicInteger;

import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

public final class NativeAdapters {
    private static volatile Context appContext;
    private static final AtomicInteger NEXT_DB_ID = new AtomicInteger(1);
    private static final ConcurrentHashMap<Integer, SQLiteDatabase> OPEN_DBS = new ConcurrentHashMap<>();
    private static final String KEY_ALIAS = "e2a_keytar_aes_v1";
    private static final String PREFS_NAME = "e2a_keytar_store";

    public static void init(Context ctx) {
        if (ctx != null) {
            appContext = ctx.getApplicationContext();
        }
    }

    public static int sqliteOpen(String dbPath) {
        SQLiteDatabase db;
        if (":memory:".equals(dbPath)) {
            db = SQLiteDatabase.create(null);
        } else {
            db = SQLiteDatabase.openOrCreateDatabase(dbPath, null);
        }
        int id = NEXT_DB_ID.getAndIncrement();
        OPEN_DBS.put(id, db);
        return id;
    }

    public static String sqliteExec(int dbId, String sql) {
        JSONObject out = new JSONObject();
        try {
            SQLiteDatabase db = OPEN_DBS.get(dbId);
            if (db == null) throw new IllegalStateException("Database not open: " + dbId);
            for (String stmt : sql.split(";")) {
                String trimmed = stmt.trim();
                if (!trimmed.isEmpty()) {
                    db.execSQL(trimmed);
                }
            }
            out.put("ok", true);
        } catch (Throwable t) {
            try {
                out.put("ok", false);
                out.put("error", String.valueOf(t.getMessage()));
            } catch (Exception ignored) {}
        }
        return out.toString();
    }

    public static String sqliteRun(int dbId, String sql, String paramsJson) {
        JSONObject out = new JSONObject();
        try {
            SQLiteDatabase db = OPEN_DBS.get(dbId);
            if (db == null) throw new IllegalStateException("Database not open: " + dbId);
            JSONArray arr = new JSONArray(paramsJson == null ? "[]" : paramsJson);
            Object[] bindArgs = new Object[arr.length()];
            for (int i = 0; i < arr.length(); i++) {
                Object v = arr.get(i);
                bindArgs[i] = (v == JSONObject.NULL) ? null : v;
            }
            db.execSQL(sql, bindArgs);

            long changes = 0;
            long lastId = 0;
            try (Cursor c = db.rawQuery("SELECT changes(), last_insert_rowid()", null)) {
                if (c.moveToFirst()) {
                    changes = c.getLong(0);
                    lastId = c.getLong(1);
                }
            }
            out.put("ok", true);
            out.put("changes", changes);
            out.put("lastInsertRowid", lastId);
        } catch (Throwable t) {
            try {
                out.put("ok", false);
                out.put("error", String.valueOf(t.getMessage()));
            } catch (Exception ignored) {}
        }
        return out.toString();
    }

    public static String sqliteQuery(int dbId, String sql, String paramsJson) {
        JSONObject out = new JSONObject();
        try {
            SQLiteDatabase db = OPEN_DBS.get(dbId);
            if (db == null) throw new IllegalStateException("Database not open: " + dbId);
            JSONArray arr = new JSONArray(paramsJson == null ? "[]" : paramsJson);
            String[] strArgs = new String[arr.length()];
            for (int i = 0; i < arr.length(); i++) {
                Object v = arr.get(i);
                strArgs[i] = (v == null || v == JSONObject.NULL) ? null : String.valueOf(v);
            }
            JSONArray rows = new JSONArray();
            try (Cursor c = db.rawQuery(sql, strArgs)) {
                int cols = c.getColumnCount();
                while (c.moveToNext()) {
                    JSONObject row = new JSONObject();
                    for (int i = 0; i < cols; i++) {
                        String colName = c.getColumnName(i);
                        switch (c.getType(i)) {
                            case Cursor.FIELD_TYPE_NULL:
                                row.put(colName, JSONObject.NULL);
                                break;
                            case Cursor.FIELD_TYPE_INTEGER:
                                row.put(colName, c.getLong(i));
                                break;
                            case Cursor.FIELD_TYPE_FLOAT:
                                row.put(colName, c.getDouble(i));
                                break;
                            case Cursor.FIELD_TYPE_BLOB:
                                row.put(colName, Base64.encodeToString(c.getBlob(i), Base64.NO_WRAP));
                                break;
                            default:
                                row.put(colName, c.getString(i));
                                break;
                        }
                    }
                    rows.put(row);
                }
            }
            out.put("ok", true);
            out.put("rows", rows);
        } catch (Throwable t) {
            try {
                out.put("ok", false);
                out.put("error", String.valueOf(t.getMessage()));
            } catch (Exception ignored) {}
        }
        return out.toString();
    }

    public static void sqliteClose(int dbId) {
        SQLiteDatabase db = OPEN_DBS.remove(dbId);
        if (db != null && db.isOpen()) {
            db.close();
        }
    }

    private static SecretKey getOrCreateKey() throws Exception {
        KeyStore ks = KeyStore.getInstance("AndroidKeyStore");
        ks.load(null);
        if (ks.containsAlias(KEY_ALIAS)) {
            KeyStore.SecretKeyEntry entry = (KeyStore.SecretKeyEntry) ks.getEntry(KEY_ALIAS, null);
            if (entry != null) return entry.getSecretKey();
        }
        KeyGenerator kg = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
        kg.init(new KeyGenParameterSpec.Builder(
                KEY_ALIAS,
                KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT
        )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build());
        return kg.generateKey();
    }

    private static String prefKey(String service, String account) {
        return service + "\u0000" + account;
    }

    public static boolean keytarSet(String service, String account, String password) {
        if (appContext == null) return false;
        try {
            SecretKey key = getOrCreateKey();
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(Cipher.ENCRYPT_MODE, key);
            byte[] iv = cipher.getIV();
            byte[] ct = cipher.doFinal(password.getBytes(StandardCharsets.UTF_8));
            String encoded = Base64.encodeToString(iv, Base64.NO_WRAP) + ":" + Base64.encodeToString(ct, Base64.NO_WRAP);
            SharedPreferences prefs = appContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE);
            prefs.edit().putString(prefKey(service, account), encoded).apply();
            return true;
        } catch (Throwable t) {
            return false;
        }
    }

    public static String keytarGet(String service, String account) {
        if (appContext == null) return null;
        try {
            SharedPreferences prefs = appContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE);
            String encoded = prefs.getString(prefKey(service, account), null);
            if (encoded == null) return null;
            String[] parts = encoded.split(":", 2);
            if (parts.length != 2) return null;
            byte[] iv = Base64.decode(parts[0], Base64.NO_WRAP);
            byte[] ct = Base64.decode(parts[1], Base64.NO_WRAP);
            SecretKey key = getOrCreateKey();
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(Cipher.DECRYPT_MODE, key, new GCMParameterSpec(128, iv));
            byte[] pt = cipher.doFinal(ct);
            return new String(pt, StandardCharsets.UTF_8);
        } catch (Throwable t) {
            return null;
        }
    }

    public static boolean keytarDelete(String service, String account) {
        if (appContext == null) return false;
        SharedPreferences prefs = appContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE);
        String k = prefKey(service, account);
        boolean existed = prefs.contains(k);
        prefs.edit().remove(k).apply();
        return existed;
    }
}
"#
}

#[allow(clippy::too_many_arguments)]
pub fn main_activity_java(
    app_name: &str,
    app_version: &str,
    main_script: &str,
    entry_html: &str,
    preload_script: Option<&str>,
    bg_color: &str,
    build_stamp: &str,
    allowed_caps_json: &str,
    mobile_adapt: bool,
) -> String {
    let java_str = |s: &str| {
        s.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\r', "")
    };

    let preload_literal = preload_script.unwrap_or("");
    let mobile_flag = if mobile_adapt { "true" } else { "false" };
    format!(
        r##"package dev.electron2apk.runtime;

import android.app.Activity;
import android.content.Intent;
import android.content.res.AssetManager;
import android.graphics.Color;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import android.view.ViewGroup;
import android.webkit.ConsoleMessage;
import android.webkit.JavascriptInterface;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.util.Enumeration;
import java.util.UUID;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;

public final class MainActivity extends Activity {{
    private static final String TAG = "Electron2Apk";
    private static final String ORIGIN_HOST = "appassets.electron2apk.local";
    private static final String ORIGIN_BASE = "https://" + ORIGIN_HOST + "/";

    private static final String APP_NAME = "{app_name}";
    private static final String APP_VERSION = "{app_version}";
    private static final String MAIN_SCRIPT = "{main_script}";
    private static final String DEFAULT_ENTRY_HTML = "{entry_html}";
    private static final String DEFAULT_PRELOAD = "{preload_script}";
    private static final String DEFAULT_BG = "{bg_color}";
    private static final String BUILD_STAMP = "{build_stamp}";
    private static final String ALLOWED_CAPS_JSON = "{allowed_caps_json}";
    private static final boolean MOBILE_ADAPT = {mobile_flag};

    private final String bridgeToken = UUID.randomUUID().toString();
    private WebView webView;
    private final Handler mainHandler = new Handler(Looper.getMainLooper());
    private final ExecutorService ipcExecutor = Executors.newSingleThreadExecutor();
    private volatile String resolvedEntryHtml = DEFAULT_ENTRY_HTML;
    private volatile String resolvedQuery = "";
    private volatile String resolvedPreload = DEFAULT_PRELOAD;
    private volatile boolean isResumed = false;

    private final Runnable eventPump = new Runnable() {{
        @Override
        public void run() {{
            if (!isResumed) return;
            if (RustBridge.nativeHasRendererEvents()) {{
                ipcExecutor.execute(MainActivity.this::drainRendererEventsToWebView);
            }}
            mainHandler.postDelayed(this, 50);
        }}
    }};

    @Override
    protected void onCreate(Bundle savedInstanceState) {{
        super.onCreate(savedInstanceState);
        NativeAdapters.init(this);

        FrameLayout root = new FrameLayout(this);
        try {{
            root.setBackgroundColor(Color.parseColor(DEFAULT_BG));
        }} catch (IllegalArgumentException ignored) {{
            root.setBackgroundColor(Color.parseColor("#0b0e14"));
        }}

        webView = new WebView(this);
        webView.setLayoutParams(new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
        ));
        try {{
            webView.setBackgroundColor(Color.parseColor(DEFAULT_BG));
        }} catch (IllegalArgumentException ignored) {{
            webView.setBackgroundColor(Color.parseColor("#0b0e14"));
        }}
        root.addView(webView);
        setContentView(root);

        WebSettings settings = webView.getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setDomStorageEnabled(true);
        settings.setAllowFileAccess(false);
        settings.setAllowContentAccess(false);
        settings.setUseWideViewPort(true);
        settings.setLoadWithOverviewMode(true);
        settings.setMediaPlaybackRequiresUserGesture(false);

        webView.addJavascriptInterface(new E2ABridge(), "__e2aNative");

        webView.setWebChromeClient(new WebChromeClient() {{
            @Override
            public boolean onConsoleMessage(ConsoleMessage msg) {{
                Log.i(TAG, "[WebView:" + msg.messageLevel() + "] " + msg.message() + " (" + msg.sourceId() + ":" + msg.lineNumber() + ")");
                return true;
            }}
        }});

        webView.setWebViewClient(new WebViewClient() {{
            @Override
            public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {{
                Uri url = request.getUrl();
                if (url == null) return true;
                if ("https".equalsIgnoreCase(url.getScheme()) && ORIGIN_HOST.equalsIgnoreCase(url.getHost())) {{
                    return false;
                }}
                if ("http".equalsIgnoreCase(url.getScheme()) || "https".equalsIgnoreCase(url.getScheme())) {{
                    try {{
                        startActivity(new Intent(Intent.ACTION_VIEW, url));
                    }} catch (Exception ignored) {{}}
                }} else {{
                    Log.w(TAG, "Blocked unsafe WebView navigation to: " + url);
                }}
                return true;
            }}

            @Override
            public WebResourceResponse shouldInterceptRequest(WebView view, WebResourceRequest request) {{
                Uri url = request.getUrl();
                if (url == null || !ORIGIN_HOST.equalsIgnoreCase(url.getHost())) {{
                    return super.shouldInterceptRequest(view, request);
                }}
                String path = url.getPath();
                if (path == null || path.equals("/") || path.isEmpty()) {{
                    path = resolvedEntryHtml;
                }} else if (path.startsWith("/")) {{
                    path = path.substring(1);
                }}

                if ("__e2a_preload__.js".equals(path)) {{
                    String js = buildPreloadBundle();
                    return new WebResourceResponse(
                            "application/javascript",
                            "UTF-8",
                            new ByteArrayInputStream(js.getBytes(StandardCharsets.UTF_8))
                    );
                }}

                try {{
                    byte[] data = readAssetBytes("app/" + path);
                    String mime = guessMime(path);
                    if ("text/html".equals(mime) && path.equals(resolvedEntryHtml)) {{
                        String html = new String(data, StandardCharsets.UTF_8);
                        String inject = "<script src=\"" + ORIGIN_BASE + "__e2a_preload__.js\"></script>";
                        String patched;
                        int headIdx = html.toLowerCase().indexOf("<head>");
                        if (headIdx >= 0) {{
                            int insertAt = headIdx + 6;
                            patched = html.substring(0, insertAt) + "\n" + inject + html.substring(insertAt);
                        }} else {{
                            patched = inject + "\n" + html;
                        }}
                        data = patched.getBytes(StandardCharsets.UTF_8);
                    }}
                    return new WebResourceResponse(mime, "UTF-8", new ByteArrayInputStream(data));
                }} catch (IOException e) {{
                    Log.w(TAG, "Missing asset: app/" + path);
                    return new WebResourceResponse("text/plain", "UTF-8", 404, "Not Found", null,
                            new ByteArrayInputStream(("Not found: " + path).getBytes(StandardCharsets.UTF_8)));
                }}
            }}

            @Override
            public void onPageFinished(WebView view, String url) {{
                super.onPageFinished(view, url);
                ipcExecutor.execute(() -> {{
                    RustBridge.nativeSendIpc("__e2a:did-finish-load", "[]");
                    drainRendererEventsToWebView();
                }});
            }}
        }});

        ipcExecutor.execute(() -> {{
            File appDir = new File(getFilesDir(), "app");
            try {{
                extractAssetsIfNeeded(appDir);
            }} catch (IOException e) {{
                Log.e(TAG, "Asset extraction failed", e);
            }}

            String initJson = RustBridge.nativeInit(
                    getFilesDir().getAbsolutePath(),
                    getCacheDir().getAbsolutePath(),
                    appDir.getAbsolutePath(),
                    MAIN_SCRIPT,
                    APP_NAME,
                    APP_VERSION,
                    ALLOWED_CAPS_JSON
            );
            Log.i(TAG, "RustBridge.nativeInit -> " + initJson);

            try {{
                JSONObject cfg = new JSONObject(initJson);
                if (cfg.optBoolean("ok", false)) {{
                    String entry = cfg.optString("entryHtml", DEFAULT_ENTRY_HTML);
                    if (!entry.isEmpty()) resolvedEntryHtml = entry;
                    String q = cfg.optString("entryQuery", "");
                    if (!q.isEmpty()) resolvedQuery = q;
                    String pre = cfg.optString("preloadScript", "");
                    if (!pre.isEmpty()) resolvedPreload = pre;
                }}
            }} catch (Exception e) {{
                Log.e(TAG, "Failed parsing initJson", e);
            }}

            String targetUrl = ORIGIN_BASE + resolvedEntryHtml + (resolvedQuery.isEmpty() ? "" : "?" + resolvedQuery);
            mainHandler.post(() -> webView.loadUrl(targetUrl));
        }});
    }}

    @Override
    protected void onResume() {{
        super.onResume();
        isResumed = true;
        mainHandler.postDelayed(eventPump, 50);
    }}

    @Override
    protected void onPause() {{
        isResumed = false;
        mainHandler.removeCallbacks(eventPump);
        super.onPause();
    }}

    @Override
    protected void onDestroy() {{
        super.onDestroy();
        ipcExecutor.shutdownNow();
    }}

    @Override
    public void onBackPressed() {{
        if (webView != null && webView.canGoBack()) {{
            webView.goBack();
        }} else {{
            super.onBackPressed();
        }}
    }}

    private void extractAssetsIfNeeded(File appDir) throws IOException {{
        File stampFile = new File(appDir, ".e2a_stamp");
        if (stampFile.isFile()) {{
            byte[] existing = readFileBytes(stampFile);
            if (BUILD_STAMP.equals(new String(existing, StandardCharsets.UTF_8))) {{
                return;
            }}
        }}
        deleteRecursive(appDir);
        if (!appDir.exists()) appDir.mkdirs();

        String apkPath = getApplicationInfo().sourceDir;
        if (apkPath != null) {{
            try (ZipFile zf = new ZipFile(apkPath)) {{
                Enumeration<? extends ZipEntry> entries = zf.entries();
                byte[] buf = new byte[32768];
                while (entries.hasMoreElements()) {{
                    ZipEntry ze = entries.nextElement();
                    if (ze.isDirectory()) continue;
                    String name = ze.getName();
                    if (!name.startsWith("assets/app/")) continue;
                    String rel = name.substring("assets/app/".length());
                    if (rel.isEmpty() || rel.contains("..")) continue;
                    File outFile = new File(appDir, rel);
                    File parent = outFile.getParentFile();
                    if (parent != null && !parent.exists()) parent.mkdirs();
                    try (InputStream in = zf.getInputStream(ze); FileOutputStream out = new FileOutputStream(outFile)) {{
                        int n;
                        while ((n = in.read(buf)) > 0) {{
                            out.write(buf, 0, n);
                        }}
                    }}
                }}
            }}
        }} else {{
            copyAssetTree("app", appDir);
        }}

        try (FileOutputStream fos = new FileOutputStream(stampFile)) {{
            fos.write(BUILD_STAMP.getBytes(StandardCharsets.UTF_8));
        }}
    }}

    private void copyAssetTree(String assetPath, File dest) throws IOException {{
        AssetManager am = getAssets();
        String[] children = am.list(assetPath);
        if (children == null || children.length == 0) {{
            File parent = dest.getParentFile();
            if (parent != null && !parent.exists()) parent.mkdirs();
            try (InputStream in = am.open(assetPath); FileOutputStream out = new FileOutputStream(dest)) {{
                byte[] buf = new byte[16384];
                int n;
                while ((n = in.read(buf)) > 0) {{
                    out.write(buf, 0, n);
                }}
            }}
        }} else {{
            if (!dest.exists()) dest.mkdirs();
            for (String child : children) {{
                copyAssetTree(assetPath + "/" + child, new File(dest, child));
            }}
        }}
    }}

    private byte[] readAssetBytes(String assetPath) throws IOException {{
        try (InputStream in = getAssets().open(assetPath)) {{
            byte[] buf = new byte[16384];
            java.io.ByteArrayOutputStream baos = new java.io.ByteArrayOutputStream();
            int n;
            while ((n = in.read(buf)) > 0) {{
                baos.write(buf, 0, n);
            }}
            return baos.toByteArray();
        }}
    }}

    private byte[] readFileBytes(File f) throws IOException {{
        try (InputStream in = new java.io.FileInputStream(f)) {{
            byte[] buf = new byte[(int) f.length()];
            int off = 0;
            while (off < buf.length) {{
                int n = in.read(buf, off, buf.length - off);
                if (n < 0) break;
                off += n;
            }}
            return buf;
        }}
    }}

    private void deleteRecursive(File f) {{
        if (!f.exists()) return;
        if (f.isDirectory()) {{
            File[] list = f.listFiles();
            if (list != null) {{
                for (File c : list) deleteRecursive(c);
            }}
        }}
        f.delete();
    }}

    private String guessMime(String path) {{
        String lower = path.toLowerCase();
        if (lower.endsWith(".html") || lower.endsWith(".htm")) return "text/html";
        if (lower.endsWith(".js") || lower.endsWith(".mjs") || lower.endsWith(".cjs")) return "application/javascript";
        if (lower.endsWith(".css")) return "text/css";
        if (lower.endsWith(".json")) return "application/json";
        if (lower.endsWith(".svg")) return "image/svg+xml";
        if (lower.endsWith(".png")) return "image/png";
        if (lower.endsWith(".jpg") || lower.endsWith(".jpeg")) return "image/jpeg";
        if (lower.endsWith(".webp")) return "image/webp";
        if (lower.endsWith(".wasm")) return "application/wasm";
        if (lower.endsWith(".woff2")) return "font/woff2";
        if (lower.endsWith(".woff")) return "font/woff";
        return "application/octet-stream";
    }}

    private String buildPreloadBundle() {{
        String userPreload = "";
        if (resolvedPreload != null && !resolvedPreload.isEmpty()) {{
            try {{
                userPreload = new String(readAssetBytes("app/" + resolvedPreload), StandardCharsets.UTF_8);
            }} catch (IOException e) {{
                Log.w(TAG, "Could not load preload script: " + resolvedPreload);
            }}
        }}

        String mobileHook = MOBILE_ADAPT ? (
            "  window.addEventListener('DOMContentLoaded', () => {{\n" +
            "    let lpTimer = null; let sx = 0; let sy = 0;\n" +
            "    document.addEventListener('touchstart', (e) => {{\n" +
            "      if (e.touches.length !== 1) return;\n" +
            "      const t = e.touches[0]; sx = t.clientX; sy = t.clientY;\n" +
            "      const el = document.elementFromPoint(sx, sy);\n" +
            "      if (el && (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA')) return;\n" +
            "      lpTimer = setTimeout(() => {{\n" +
            "        if (el) el.dispatchEvent(new MouseEvent('contextmenu', {{ bubbles: true, cancelable: true, clientX: sx, clientY: sy, button: 2 }}));\n" +
            "      }}, 550);\n" +
            "    }}, {{ passive: true }});\n" +
            "    document.addEventListener('touchmove', (e) => {{\n" +
            "      if (!lpTimer || e.touches.length !== 1) return;\n" +
            "      const t = e.touches[0];\n" +
            "      if (Math.hypot(t.clientX - sx, t.clientY - sy) > 10) {{ clearTimeout(lpTimer); lpTimer = null; }}\n" +
            "    }}, {{ passive: true }});\n" +
            "    const clearLp = () => {{ if (lpTimer) {{ clearTimeout(lpTimer); lpTimer = null; }} }};\n" +
            "    document.addEventListener('touchend', clearLp, {{ passive: true }});\n" +
            "    document.addEventListener('touchcancel', clearLp, {{ passive: true }});\n" +
            "  }});\n"
        ) : "";

        String prelude =
            "(function() {{\n" +
            "  if (window.__e2aBootstrapped) return;\n" +
            "  window.__e2aBootstrapped = true;\n" +
            "  const _native = window.__e2aNative;\n" +
            "  const _tok = " + JSONObject.quote(bridgeToken) + ";\n" +
            "  try {{ delete window.__e2aNative; }} catch (_) {{}}\n" +
            "  if (window.__e2aNative) {{ try {{ Object.defineProperty(window, '__e2aNative', {{ value: undefined, writable: false, configurable: false }}); }} catch (_) {{}} }}\n" +
            "  const pending = new Map();\n" +
            "  const listeners = new Map();\n" +
            "  let nextReq = 1;\n" +
            "  window.__e2aResolve = function(reqId, respJson) {{\n" +
            "    const entry = pending.get(reqId);\n" +
            "    if (!entry) return;\n" +
            "    pending.delete(reqId);\n" +
            "    try {{\n" +
            "      const resp = JSON.parse(respJson);\n" +
            "      if (resp.ok) entry.resolve(resp.data);\n" +
            "      else entry.reject(new Error(resp.error || 'IPC error'));\n" +
            "    }} catch (e) {{ entry.reject(e); }}\n" +
            "  }};\n" +
            "  window.__e2aEmit = function(channel, argsJson) {{\n" +
            "    const list = listeners.get(channel) || [];\n" +
            "    let args = [];\n" +
            "    try {{ args = JSON.parse(argsJson || '[]'); }} catch (_) {{}}\n" +
            "    for (const fn of list) fn({{}}, ...args);\n" +
            "  }};\n" +
            "  const ipcRenderer = Object.freeze({{\n" +
            "    invoke: (channel, ...args) => new Promise((resolve, reject) => {{\n" +
            "      const id = nextReq++;\n" +
            "      pending.set(id, {{ resolve, reject }});\n" +
            "      _native.invoke(_tok, id, String(channel), JSON.stringify(args));\n" +
            "    }}),\n" +
            "    send: (channel, ...args) => _native.send(_tok, String(channel), JSON.stringify(args)),\n" +
            "    on: (channel, fn) => {{\n" +
            "      const ch = String(channel);\n" +
            "      if (!listeners.has(ch)) listeners.set(ch, []);\n" +
            "      listeners.get(ch).push(fn);\n" +
            "    }},\n" +
            "    once: (channel, fn) => {{\n" +
            "      const wrap = (e, ...a) => {{ ipcRenderer.removeListener(channel, wrap); fn(e, ...a); }};\n" +
            "      ipcRenderer.on(channel, wrap);\n" +
            "    }},\n" +
            "    removeListener: (channel, fn) => {{\n" +
            "      const list = listeners.get(String(channel));\n" +
            "      if (!list) return;\n" +
            "      const i = list.indexOf(fn);\n" +
            "      if (i >= 0) list.splice(i, 1);\n" +
            "    }},\n" +
            "  }});\n" +
            "  const contextBridge = Object.freeze({{\n" +
            "    exposeInMainWorld: (key, api) => {{\n" +
            "      const frozen = (api && typeof api === 'object') ? Object.freeze(api) : api;\n" +
            "      Object.defineProperty(window, String(key), {{ value: frozen, writable: false, configurable: false, enumerable: true }});\n" +
            "    }}\n" +
            "  }});\n" +
            "  const webUtils = Object.freeze({{ getPathForFile: (f) => (f && f.name) || '' }});\n" +
            "  const electronShim = Object.freeze({{ ipcRenderer, contextBridge, webUtils }});\n" +
            "  window.__electron2apk = Object.freeze({{\n" +
            "    getTelemetry: () => JSON.parse(_native.getTelemetry(_tok)),\n" +
            "  }});\n" +
            "  const requireShim = (id) => {{\n" +
            "    if (id === 'electron') return electronShim;\n" +
            "    throw new Error('Unsupported preload require: ' + id);\n" +
            "  }};\n" +
            "  if (!window.process) window.process = {{ argv: [], type: 'renderer', platform: 'android', arch: 'arm64', versions: {{ electron: '33.0.0-e2a', node: '22.0.0-boa', chrome: '130.0', rust: '1.99' }} }};\n" +
            mobileHook +
            "  (function(require) {{\n" +
            userPreload + "\n" +
            "  }})(requireShim);\n" +
            "}})();\n";
        return prelude;
    }}

    private void drainRendererEventsToWebView() {{
        try {{
            String eventsJson = RustBridge.nativeDrainRendererEvents();
            JSONArray arr = new JSONArray(eventsJson);
            if (arr.length() == 0) return;
            for (int i = 0; i < arr.length(); i++) {{
                JSONObject ev = arr.getJSONObject(i);
                String ch = ev.optString("channel", "");
                String argsStr = ev.opt("args") != null ? ev.get("args").toString() : "[]";
                if ("__e2a:openExternal".equals(ch)) {{
                    JSONArray a = new JSONArray(argsStr);
                    String url = a.optString(0, "");
                    if (!url.isEmpty()) {{
                        mainHandler.post(() -> {{
                            try {{
                                startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(url)));
                            }} catch (Exception ignored) {{}}
                        }});
                    }}
                    continue;
                }}
                String js = "window.__e2aEmit && window.__e2aEmit(" + JSONObject.quote(ch) + "," + JSONObject.quote(argsStr) + ");";
                mainHandler.post(() -> webView.evaluateJavascript(js, null));
            }}
        }} catch (Exception e) {{
            Log.w(TAG, "drainRendererEvents error", e);
        }}
    }}

    public final class E2ABridge {{
        private void verifyToken(String token) {{
            if (!bridgeToken.equals(token)) {{
                throw new SecurityException("Unauthorized electron2apk bridge call");
            }}
        }}

        @JavascriptInterface
        public void invoke(final String token, final int reqId, final String channel, final String argsJson) {{
            verifyToken(token);
            ipcExecutor.execute(() -> {{
                String respJson = RustBridge.nativeInvokeIpc(channel, argsJson);
                String js = "window.__e2aResolve && window.__e2aResolve(" + reqId + "," + JSONObject.quote(respJson) + ");";
                mainHandler.post(() -> webView.evaluateJavascript(js, null));
                drainRendererEventsToWebView();
            }});
        }}

        @JavascriptInterface
        public void send(final String token, final String channel, final String argsJson) {{
            verifyToken(token);
            ipcExecutor.execute(() -> {{
                RustBridge.nativeSendIpc(channel, argsJson);
                drainRendererEventsToWebView();
            }});
        }}

        @JavascriptInterface
        public String getTelemetry(final String token) {{
            verifyToken(token);
            return RustBridge.nativeGetTelemetry();
        }}
    }}
}}
"##,
        app_name = java_str(app_name),
        app_version = java_str(app_version),
        main_script = java_str(main_script),
        entry_html = java_str(entry_html),
        preload_script = java_str(preload_literal),
        bg_color = java_str(bg_color),
        build_stamp = java_str(build_stamp),
        allowed_caps_json = java_str(allowed_caps_json),
        mobile_flag = mobile_flag,
    )
}

/// Generate a crisp 192x192 RGBA PNG icon with zero external image dependencies.
pub fn generate_default_icon_png() -> Vec<u8> {
    let w = 192u32;
    let h = 192u32;
    let mut raw = Vec::with_capacity((h as usize) * (1 + (w as usize) * 4));

    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            let fx = x as f32 - 96.0;
            let fy = y as f32 - 96.0;
            let corner_x = (fx.abs() - 62.0).max(0.0);
            let corner_y = (fy.abs() - 62.0).max(0.0);
            let dist = (corner_x * corner_x + corner_y * corner_y).sqrt();

            if dist > 26.0 {
                raw.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }

            let r_center = (fx * fx + fy * fy).sqrt();
            let mut r = 13u8;
            let mut g = 18u8;
            let mut b = 28u8;

            if dist > 21.5 {
                r = 16;
                g = 185;
                b = 129;
            } else {
                if (r_center - 44.0).abs() < 4.5 {
                    r = 34;
                    g = 211;
                    b = 238;
                }
                if r_center < 22.0 {
                    r = 16;
                    g = 185;
                    b = 129;
                }
                if r_center < 11.0 {
                    r = 236;
                    g = 253;
                    b = 245;
                }
            }
            raw.extend_from_slice(&[r, g, b, 255]);
        }
    }

    encode_rgba_png(w, h, &raw)
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in data {
        s1 = (s1 + u32::from(b)) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    (s2 << 16) | s1
}

fn push_chunk(out: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(payload);
    let mut crc_buf = Vec::with_capacity(4 + payload.len());
    crc_buf.extend_from_slice(tag);
    crc_buf.extend_from_slice(payload);
    out.extend_from_slice(&crc32(&crc_buf).to_be_bytes());
}

fn encode_rgba_png(w: u32, h: u32, scanlines: &[u8]) -> Vec<u8> {
    let mut png = Vec::new();
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    push_chunk(&mut png, b"IHDR", &ihdr);

    let mut zlib = Vec::with_capacity(scanlines.len() + 64);
    zlib.extend_from_slice(&[0x78, 0x01]);
    let chunks: Vec<&[u8]> = scanlines.chunks(65535).collect();
    for (i, ch) in chunks.iter().enumerate() {
        let is_last = if i + 1 == chunks.len() { 1u8 } else { 0u8 };
        let len = ch.len() as u16;
        let nlen = !len;
        zlib.push(is_last);
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&nlen.to_le_bytes());
        zlib.extend_from_slice(ch);
    }
    zlib.extend_from_slice(&adler32(scanlines).to_be_bytes());
    push_chunk(&mut png, b"IDAT", &zlib);
    push_chunk(&mut png, b"IEND", &[]);
    png
}
