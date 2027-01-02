import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

/** The folder of the repository. */
val repository: Directory = rootProject.layout.projectDirectory.dir("../../..")

/**
 * The phone's core in Rust and the Kotlin that calls it. They are built by `scripts/phone/build-android.mjs` when their sources have
 * changed, or taken from a folder that it has filled already: `-PcoyCore=<folder>`.
 */
abstract class CoreTask : DefaultTask() {
    @get:Inject abstract val exec: ExecOperations

    @get:Inject abstract val files: FileSystemOperations

    @get:InputFiles
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val sources: ConfigurableFileCollection

    @get:InputDirectory
    @get:Optional
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val built: DirectoryProperty

    @get:Internal abstract val script: RegularFileProperty

    @get:OutputDirectory abstract val libraries: DirectoryProperty

    @get:OutputDirectory abstract val kotlin: DirectoryProperty

    @TaskAction
    fun make() {
        val from =
            built.asFile.orNull ?: temporaryDir.also { out ->
                exec.exec { commandLine("node", script.get().asFile.path, "--out", out.path) }
            }
        files.sync {
            from(from.resolve("jniLibs"))
            into(libraries)
        }
        files.sync {
            from(from.resolve("kotlin"))
            into(kotlin)
        }
    }
}

/** Files of the repository as resources of the app, under the names that Android's resources may have: the desktop's fonts, the licences. */
abstract class RepositoryTask : DefaultTask() {
    @get:Inject abstract val files: FileSystemOperations

    @get:InputFiles
    @get:PathSensitive(PathSensitivity.NAME_ONLY)
    abstract val fonts: ConfigurableFileCollection

    @get:InputFiles
    @get:PathSensitive(PathSensitivity.NAME_ONLY)
    abstract val texts: ConfigurableFileCollection

    @get:OutputDirectory abstract val resources: DirectoryProperty

    @TaskAction
    fun copy() {
        files.sync {
            from(fonts) { into("font") }
            from(texts) { into("raw") }
            into(resources)
            rename { it.lowercase().replace(Regex("[-.](?=.*[.])"), "_") }
        }
    }
}

val core =
    tasks.register<CoreTask>("coreLibrary") {
        script = repository.file("scripts/phone/build-android.mjs")
        val folder = providers.gradleProperty("coyCore")
        if (folder.isPresent) {
            built = rootProject.layout.projectDirectory.dir(folder.get())
        } else {
            sources.from(script)
            sources.from(
                // `crates` of the core and of the desktop hold more than the phone needs; a change there costs one build too many.
                fileTree(repository) {
                    include("native/phone/crates/**", "native/phone/Cargo.*", "rust-toolchain.toml")
                    include("native/core/crates/**", "native/desktop/crates/coy-presentation/**")
                    exclude("**/target/**", "**/tests/**")
                },
            )
        }
    }

val files =
    tasks.register<RepositoryTask>("repositoryFiles") {
        val folder = repository.dir("native/desktop/assets/fonts")
        val names = listOf("Pretendard-Medium.otf", "Pretendard-SemiBold.otf", "Pretendard-Bold.otf", "CoyMono-Regular.ttf")
        fonts.from(names.map(folder::file))
        texts.from("../NOTICE.md", "../licenses/MIT.txt")
        val licences = listOf("Apache-2.0", "MPL-2.0", "desktop-fonts-OFL-1.1", "rust-crates-phone-NOTICE")
        texts.from(licences.map { repository.file("LICENSES/$it.txt") })
    }

// The release that the app belongs to: release.yml names it, and a build beside one is the first.
val coyVersion = providers.gradleProperty("coyVersion").getOrElse("0.1.0")

/** Android replaces an app only with a larger number: 0.2.13 is 2013, and 1.4.0 is 1004000. What stands behind a hyphen does not count. */
fun numberOf(version: String): Int {
    val (major, minor, patch) = version.substringBefore('-').split('.').map(String::toInt)
    require(minor < 1_000 && patch < 1_000) { "$version has no number" }
    return major * 1_000_000 + minor * 1_000 + patch
}

android {
    namespace = "dev.dkk115.coy"
    compileSdk { version = release(37) { minorApiLevel = 2 } }
    buildToolsVersion = "37.0.0"

    defaultConfig {
        applicationId = "dev.dkk115.coy"
        minSdk = 31
        targetSdk = 37
        versionCode = numberOf(coyVersion)
        versionName = coyVersion
    }

    // One APK for phones and tablets, and one for the emulator: nobody carries the library of the other. JNA brings one for every system.
    splits.abi {
        isEnable = true
        reset()
        include("arm64-v8a", "x86_64")
        isUniversalApk = false
    }

    // The languages of the app. The libraries have words in seventy more, which would stand between English ones.
    androidResources.localeFilters += listOf("en", "de", "es", "fr", "it", "ja", "ko", "pt", "ru", "vi", "b+zh+Hans", "b+zh+Hant", "zh-rCN", "zh-rTW")

    buildFeatures {
        compose = true
        buildConfig = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildTypes {
        debug { applicationIdSuffix = ".debug" }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "rules.pro")
        }
    }

    packaging {
        // Loaded out of the APK as they lie there: nothing is unpacked at the installation.
        jniLibs.useLegacyPackaging = false
        resources.excludes += listOf("META-INF/AL2.0", "META-INF/LGPL2.1", "META-INF/LICENSE.md", "META-INF/*.version")
    }

    testOptions {
        unitTests.isIncludeAndroidResources = true
        unitTests.all {
            it.maxHeapSize = "768m"
            it.systemProperty("robolectric.graphicsMode", "NATIVE")
            // Robolectric fetches the Android it runs by itself: from the mirror too (settings.gradle.kts).
            it.systemProperty("robolectric.dependency.repo.id", "maven-central-mirror")
            it.systemProperty("robolectric.dependency.repo.url", "https://maven-central.storage-download.googleapis.com/maven2")
            it.systemProperty("robolectric.pixelCopyRenderMode", "hardware")
            it.systemProperty("roborazzi.test.record", "true")
            it.systemProperty("coy.kept", layout.projectDirectory.dir("src/test/resources/kept").asFile.path)
            providers.gradleProperty("keptAfter").orNull?.let { version ->
                it.systemProperty("coy.keptAfter", version)
                it.outputs.upToDateWhen { false }
            }
            // `-Ppictures=<folder>` draws every screen into that folder. Without it the pictures are laid out and drawn, and not kept.
            val pictures = providers.gradleProperty("pictures")
            it.inputs.property("pictures", pictures).optional(true)
            if (pictures.isPresent) {
                it.systemProperty("coy.pictures", rootProject.layout.projectDirectory.dir(pictures.get()).asFile.path)
                // `-Ppicture=<pattern>` draws only those whose name has it.
                it.systemProperty("coy.picture", providers.gradleProperty("picture").getOrElse(""))
                it.outputs.upToDateWhen { false }
            }
            // The library for this machine: `cargo build -p coy-phone --lib` in native/phone. The tests that need it are skipped without.
            providers.gradleProperty("realLibrary").orNull?.let { library ->
                it.systemProperty("jna.library.path", library)
                // Android's cleaner of native memory lies on one of Java's own, which other code may not see here.
                it.jvmArgs("--add-exports=java.base/jdk.internal.ref=ALL-UNNAMED")
                it.outputs.upToDateWhen { false }
            }
            // Set by scripts/phone/app-with-core.mjs: a core that runs.
            providers.gradleProperty("realCore").orNull?.let { core ->
                it.systemProperty("coy.core", core)
                providers.gradleProperty("realPairing").orNull?.let { folder -> it.systemProperty("coy.pairing", folder) }
            }
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_17
        allWarningsAsErrors = true
    }
}

androidComponents {
    onVariants { variant ->
        variant.sources.jniLibs?.addGeneratedSourceDirectory(core, CoreTask::libraries)
        variant.sources.kotlin?.addGeneratedSourceDirectory(core, CoreTask::kotlin)
        variant.sources.res?.addGeneratedSourceDirectory(files, RepositoryTask::resources)
    }
}

val ktlint = configurations.create("ktlint")

/** `ktlint` says what is not written as the rest is, `ktlintFormat` rewrites it. */
fun JavaExec.ktlint(vararg options: String) {
    group = "verification"
    classpath = ktlint
    mainClass = "com.pinterest.ktlint.Main"
    workingDir = rootDir
    args(*options, "*/src/**/*.kt", "**/*.gradle.kts", "!**/build/**")
    // It reaches into the compiler, which is closed to it otherwise.
    jvmArgs("--add-opens=java.base/java.lang=ALL-UNNAMED")
}

tasks.register<JavaExec>("ktlint") {
    description = "Checks how the Kotlin is written."
    ktlint("--relative")
}

tasks.register<JavaExec>("ktlintFormat") {
    description = "Writes the Kotlin as it should be."
    ktlint("--relative", "--format")
}

dependencies {
    ktlint(libs.ktlint.cli) { attributes { attribute(Bundling.BUNDLING_ATTRIBUTE, objects.named(Bundling.EXTERNAL)) } }

    implementation(platform(libs.compose.bom))
    implementation(libs.compose.foundation)
    implementation(libs.compose.material3)
    implementation(libs.compose.ui)
    implementation(libs.compose.ui.tooling.preview)
    implementation(libs.activity.compose)
    implementation(libs.lifecycle.runtime.compose)
    implementation(libs.navigation3.runtime)
    implementation(libs.navigation3.ui)
    implementation(libs.coroutines.android)
    implementation(libs.camera.camera2)
    implementation(libs.camera.compose)
    implementation(libs.camera.lifecycle)
    implementation(libs.webkit)
    implementation(libs.zxing)
    implementation(libs.commonmark)
    implementation(libs.commonmark.autolink)
    implementation(libs.commonmark.strikethrough)
    implementation(libs.commonmark.tables)
    implementation(libs.commonmark.tasks)
    implementation(variantOf(libs.jna) { artifactType("aar") })

    debugImplementation(libs.compose.ui.tooling)
    debugImplementation(libs.compose.ui.test.manifest)

    testImplementation(platform(libs.compose.bom))
    testImplementation(libs.compose.ui.test)
    testImplementation(libs.coroutines.test)
    // The app's own JNA has the libraries of Android alone.
    testImplementation(libs.jna)
    testImplementation(libs.junit)
    testImplementation(libs.robolectric)
    testImplementation(libs.roborazzi)
    testImplementation(libs.roborazzi.compose)
}
