plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    // Translations shared with the PC app: assets/lang/<code>.json.
    sourceSets.getByName("main").assets.srcDirs("../../i18n")

    namespace = "app.iruist"
    compileSdk = 37
    compileSdkMinor = 1

    defaultConfig {
        applicationId = "app.iruist"
        minSdk = 29
        targetSdk = 37
        versionCode = 10
        versionName = "0.1.9"
    }

    signingConfigs {
        // Debug key is fine for sideloading; replace for a store release.
        getByName("debug")
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.getByName("debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2026.12.00")
    implementation(composeBom)
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.core:core-ktx:1.20.0")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.11.1")
    implementation("com.squareup.okhttp3:okhttp:5.5.1")
    // QR scanning through Google Play services: no camera permission, no bundled model.
    implementation("com.google.android.gms:play-services-code-scanner:16.1.0")
    // QR scanning without Google Play services (Huawei and other phones without Google).
    implementation("com.journeyapps:zxing-android-embedded:4.3.0")
    // The scanner pulls an old Fragment; ActivityResult APIs need 1.3+.
    implementation("androidx.fragment:fragment-ktx:1.8.5")
}
