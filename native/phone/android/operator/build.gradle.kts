import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    alias(libs.plugins.android.application)
}

// The hands and eyes of the phone lab (scripts/phone/lab.mjs). It is installed beside the app in an emulator and is part of no release.
android {
    namespace = "dev.dkk115.coy.operator"
    compileSdk { version = release(37) { minorApiLevel = 2 } }
    buildToolsVersion = "37.0.0"

    defaultConfig {
        applicationId = "dev.dkk115.coy.operator"
        // The emulator of the lab is newer than this. The app itself runs from 31 on.
        minSdk = 34
        targetSdk = 37
        versionCode = 1
        versionName = "1"
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_17
        allWarningsAsErrors = true
    }
}
