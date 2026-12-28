# Crash reports stay readable: R8 shrinks and optimizes, but keeps class and member names.
-dontobfuscate

# Android instantiates these components by the names in AndroidManifest.xml.
-keep class de.bubblebuffer.bubbleplay.ui.MainActivity { *; }
-keep class de.bubblebuffer.bubbleplay.flutter.ShareActivity { *; }
-keep class de.bubblebuffer.bubbleplay.flutter.PairLinkActivity { *; }
-keep class de.bubblebuffer.bubbleplay.ui.SessionService { *; }

# BouncyCastle is used only through its lightweight API (Ed25519, X25519, Argon2id):
# no JCA provider is registered and no class is loaded by name, so it needs no rule.
