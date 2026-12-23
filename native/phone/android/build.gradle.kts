buildscript {
    dependencies {
        // AGP compiles Kotlin itself, with the version that stands here in place of the one it was made with.
        classpath(libs.kotlin.gradle)
    }
}

plugins {
    alias(libs.plugins.android.application) apply false
    alias(libs.plugins.kotlin.compose) apply false
}
