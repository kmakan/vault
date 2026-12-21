import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

// FOSS-сборка (F-Droid): VAULT_FOSS=1 убирает Firebase/Google Services и
// подставляет src/foss вместо src/fcm. Основная сборка остаётся с FCM.
val vaultFoss = System.getenv("VAULT_FOSS") == "1" || project.hasProperty("vaultFoss")
if (!vaultFoss) {
    apply(plugin = "com.google.gms.google-services")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

android {
    compileSdk = 36
    namespace = "com.vault.vault"
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        applicationId = "com.vault.vault"
        minSdk = 24
        targetSdk = 36
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
        // Только arm64: prebuilt-статический libopus доступен лишь для aarch64;
        // кросс-сборка opus под armv7/x86 поломана в upstream audiopus_sys.
        ndk {
            abiFilters += "arm64-v8a"
        }
    }
    // Без VAULT_KEYSTORE release остаётся unsigned — так собирает F-Droid.
    val releaseKeystore = System.getenv("VAULT_KEYSTORE").orEmpty()
    if (releaseKeystore.isNotEmpty()) {
        signingConfigs {
            create("release") {
                storeFile = file(releaseKeystore)
                storePassword = System.getenv("VAULT_KEYSTORE_PASS") ?: ""
                keyAlias = "vault"
                keyPassword = System.getenv("VAULT_KEYSTORE_PASS") ?: ""
            }
        }
    }
    buildTypes {
        getByName("debug") {
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            packaging {                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
                jniLibs.keepDebugSymbols.add("*/armeabi-v7a/*.so")
                jniLibs.keepDebugSymbols.add("*/x86/*.so")
                jniLibs.keepDebugSymbols.add("*/x86_64/*.so")
            }
        }
        getByName("release") {
            signingConfigs.findByName("release")?.let { signingConfig = it }
            isMinifyEnabled = true
            proguardFiles(
                *fileTree(".") { include("**/*.pro") }
                    .plus(getDefaultProguardFile("proguard-android-optimize.txt"))
                    .toList().toTypedArray()
            )
        }
    }
    kotlinOptions {
        jvmTarget = "1.8"
    }
    buildFeatures {
        buildConfig = true
    }
    sourceSets {
        getByName("main") {
            java.srcDir(if (vaultFoss) "src/foss/java" else "src/fcm/java")
        }
    }
}

rust {
    rootDirRel = "../../../"
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("androidx.biometric:biometric:1.1.0")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    // FCM Part B: приём data-only пуша с relay → будит звонок без тапа.
    if (!vaultFoss) {
        implementation("com.google.firebase:firebase-messaging:24.0.0")
    }
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

apply(from = "tauri.build.gradle.kts")