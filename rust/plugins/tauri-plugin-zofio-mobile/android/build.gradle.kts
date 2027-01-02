import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "com.sifat.dev.zofio.mobile"
    compileSdk = 37

    defaultConfig {
        // The first version with AAudio, which plays the sound.
        minSdk = 26
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

dependencies {
    implementation("androidx.appcompat:appcompat:1.7.1")
    // Lets the user log in with the phone's Google account.
    implementation("com.google.android.gms:play-services-auth:22.0.0")
    implementation(project(":tauri-android"))
}
