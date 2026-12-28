import com.android.build.api.variant.DeviceTestBuilder
import com.android.build.api.variant.HostTestBuilder
import javax.inject.Inject
import org.gradle.process.ExecOperations

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
    id("org.jetbrains.kotlin.plugin.serialization")
    id("com.mikepenz.aboutlibraries.plugin.android")
}

// `arm64-v8a` alone ships. -Pabis=arm64-v8a,x86_64 adds the emulator's ABI
// (docs/design/android.md, "Targets").
val targetAbis = providers.gradleProperty("abis").map { it.split(",") }.getOrElse(listOf("arm64-v8a"))

// The Cargo workspace is the repository root, one level above this Gradle project.
val rustWorkspace = rootProject.layout.projectDirectory.dir("..")

// The version the build shows, and the number Android compares on an update
// (docs/design/tooling.md, "The version a build shows"). The script holds the rule, and
// fails the build for a name it refuses.
val shownVersion = providers.fileContents(rustWorkspace.file("VERSION")).asText.get().trim()
val shownVersionCode = providers.exec {
    commandLine(rustWorkspace.file(".github/scripts/version.sh").asFile.absolutePath, "code", shownVersion)
}.standardOutput.asText.get().trim().toInt()

android {
    namespace = "dev.beaw.hoard"
    // Compose 1.13 (BOM 2026.12.00) needs the 37.1 APIs or later to compile against.
    compileSdk { version = release(37) { minorApiLevel = 2 } }
    buildToolsVersion = "37.0.0"
    ndkVersion = "30.0.16248370"

    defaultConfig {
        applicationId = "dev.beaw.Hoard"
        minSdk = 31
        targetSdk = 37
        versionCode = shownVersionCode
        versionName = shownVersion
        ndk { abiFilters += targetAbis }
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    buildTypes {
        // Minified and resource-shrunk, and unsigned: CI signs it (docs/design/android.md,
        // "Building the core in"). The keep rules are in proguard-rules.pro.
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
        // Debug, with the core built with its `http-testing` feature, so the HTTP
        // contract suite can run against the OkHttp client: on the host's JVM as this
        // variant's unit test, and on a device as its instrumented test. Never shipped
        // (docs/design/android.md, "The contract suite from Kotlin").
        create("httpTesting") {
            initWith(getByName("debug"))
            // Installs beside the debug app rather than over it.
            applicationIdSuffix = ".httptesting"
        }
        // The build to run on a phone and judge speed by: the release build, signed with
        // the debug key so it installs over a debug build and keeps its data
        // (docs/design/android.md, "Building the core in").
        create("profile") {
            initWith(getByName("release"))
            signingConfig = signingConfigs.getByName("debug")
            isDebuggable = false
        }
    }
    testBuildType = "httpTesting"

    buildFeatures { compose = true }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.12.00"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material3:material3-adaptive-navigation-suite")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.activity:activity-compose:1.13.0")
    // Navigation 3; its back stack is saved through @Serializable keys.
    implementation("androidx.navigation3:navigation3-runtime:1.2.2")
    implementation("androidx.navigation3:navigation3-ui:1.2.2")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-core:1.13.0")
    // A screen's state lives in a ViewModel scoped to its Navigation 3 entry.
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.11.1")
    implementation("androidx.lifecycle:lifecycle-viewmodel-navigation3:2.11.1")
    // The generated bindings call the Rust library through JNA. The AAR carries
    // libjnidispatch.so for Android.
    implementation("net.java.dev.jna:jna:5.19.1@aar")
    // The core's HTTP trait is implemented over OkHttp (dev.beaw.hoard.http).
    implementation("com.squareup.okhttp3:okhttp:5.5.1")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.11.0")
    // The scanner: CameraX's picture and frames, and zxing-cpp reading the frames. The
    // latter declares camera-core 1.6.2; Gradle raises it to the version here.
    implementation("androidx.camera:camera-core:1.7.0")
    implementation("androidx.camera:camera-camera2:1.7.0")
    implementation("androidx.camera:camera-lifecycle:1.7.0")
    implementation("androidx.camera:camera-compose:1.7.0")
    implementation("io.github.zxing-cpp:android:3.2.2")
    // Thumbnails, through the app's one OkHttpClient (dev.beaw.hoard.ui.grid).
    implementation("io.coil-kt.coil3:coil-compose:3.7.0")
    implementation("io.coil-kt.coil3:coil-network-okhttp:3.7.0")
    // An animated GIF or WebP loops in the viewer, through Android's ImageDecoder.
    implementation("io.coil-kt.coil3:coil-gif:3.7.0")
    // The viewer: zoom, pan and tiled loading over Coil (the swipe down to close is Hoard's own).
    // Telephoto declares Coil 3.2.0; Gradle raises it to the 3.7.0 above.
    implementation("me.saket.telephoto:zoomable-image-coil3:0.19.0")
    // Playback: ExoPlayer over the app's one OkHttpClient, held by a media session service and
    // reached through a MediaController; PlayerSurface draws a video under the app's own controls.
    implementation("androidx.media3:media3-exoplayer:1.11.1")
    implementation("androidx.media3:media3-session:1.11.1")
    implementation("androidx.media3:media3-datasource-okhttp:1.11.1")
    implementation("androidx.media3:media3-ui-compose:1.11.1")
    // The open-source licences screen. The plugin lists the Gradle dependencies at build
    // time; the Rust crates come from aboutlibraries/, written by `cargo xtask licences`.
    implementation("com.mikepenz:aboutlibraries-core:15.3.0")
    implementation("com.mikepenz:aboutlibraries-compose-m3:15.3.0")

    // The HTTP contract suite, on the host's JVM. The plain JNA jar carries the
    // dispatcher library for Linux, which the AAR does not.
    testImplementation("junit:junit:4.13.2")
    testImplementation("net.java.dev.jna:jna:5.19.1")
    // The same suite on a device.
    androidTestImplementation("androidx.test:runner:1.7.0")
}

// ---------------------------------------------------------------------------------
// The Rust core, built into the app by two plain tasks: no third-party Gradle plugin.
// A third builds it for the host, for the httpTesting build type's JVM test.
// Design: docs/design/android.md, "Building the core in" and "The contract suite from
// Kotlin".
// ---------------------------------------------------------------------------------

/** Cross-compiles a crate with cargo-ndk into a `jniLibs` layout (`<abi>/lib*.so`). */
abstract class CargoNdkBuild @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    /** Everything cargo reads; a change here reruns the task. */
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val sources: ConfigurableFileCollection

    @get:Internal
    abstract val workspaceDir: DirectoryProperty

    @get:Input
    abstract val cargoPackage: Property<String>

    @get:Input
    abstract val abis: ListProperty<String>

    /** Cargo features of the package; none for the variants that ship. */
    @get:Input
    abstract val features: ListProperty<String>

    @get:Input
    abstract val apiLevel: Property<Int>

    /** The NDK is named by version for up-to-date checks, and located by directory. */
    @get:Input
    abstract val ndkVersion: Property<String>

    @get:Internal
    abstract val ndkDir: DirectoryProperty

    @get:OutputDirectory
    abstract val outputDir: DirectoryProperty

    @TaskAction
    fun build() {
        val out = outputDir.get().asFile
        out.deleteRecursively()
        exec.exec {
            workingDir = workspaceDir.get().asFile
            environment("ANDROID_NDK_HOME", ndkDir.get().asFile.absolutePath)
            commandLine(
                listOf("cargo", "ndk") +
                    abis.get().flatMap { listOf("-t", it) } +
                    listOf("--platform", apiLevel.get().toString(), "-o", out.absolutePath) +
                    listOf("build", "--release", "--locked", "-p", cargoPackage.get()) +
                    features.get().let { if (it.isEmpty()) emptyList() else listOf("--features", it.joinToString(",")) }
            )
        }
    }
}

/**
 * Builds a crate's library for the host, for tests that load it on the host's JVM, and
 * copies it into [outputDir].
 */
abstract class CargoHostBuild @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val sources: ConfigurableFileCollection

    @get:Internal
    abstract val workspaceDir: DirectoryProperty

    @get:Input
    abstract val cargoPackage: Property<String>

    @get:Input
    abstract val features: ListProperty<String>

    @get:Input
    abstract val libraryFile: Property<String>

    /** `CARGO_TARGET_DIR`, if set; relative to the workspace, as cargo reads it there. */
    @get:Input
    @get:Optional
    abstract val cargoTargetDir: Property<String>

    @get:OutputDirectory
    abstract val outputDir: DirectoryProperty

    @TaskAction
    fun build() {
        val workspace = workspaceDir.get().asFile
        exec.exec {
            workingDir = workspace
            commandLine(
                listOf("cargo", "build", "--locked", "-p", cargoPackage.get()) +
                    features.get().let { if (it.isEmpty()) emptyList() else listOf("--features", it.joinToString(",")) }
            )
        }
        val targetDir = workspace.resolve(cargoTargetDir.getOrElse("target"))
        val out = outputDir.get().asFile
        out.deleteRecursively()
        out.mkdirs()
        targetDir.resolve("debug").resolve(libraryFile.get()).copyTo(out.resolve(libraryFile.get()))
    }
}

/** Tells JNA, in a test JVM, where the host's build of the core is. */
class JnaLibraryPath(
    @get:InputDirectory
    @get:PathSensitive(PathSensitivity.NONE)
    val dir: Provider<Directory>,
) : CommandLineArgumentProvider {
    override fun asArguments() = listOf("-Djna.library.path=${dir.get().asFile.absolutePath}")
}

/**
 * Generates the Kotlin bindings from a library [CargoNdkBuild] produced, so the bindings
 * and the library packaged beside them always come from the same build.
 */
abstract class UniffiBindgen @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    /** The generator's crate and each crate's `uniffi.toml` are read too. */
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val sources: ConfigurableFileCollection

    @get:Internal
    abstract val workspaceDir: DirectoryProperty

    @get:InputDirectory
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val jniLibs: DirectoryProperty

    @get:Input
    abstract val libraryFile: Property<String>

    @get:OutputDirectory
    abstract val outputDir: DirectoryProperty

    @TaskAction
    fun generate() {
        val out = outputDir.get().asFile
        out.deleteRecursively()
        // The metadata in the library is the same for every ABI; take the first.
        val abiDir = jniLibs.get().asFile.listFiles { f -> f.isDirectory }!!.minBy { it.name }
        exec.exec {
            workingDir = workspaceDir.get().asFile
            commandLine(
                "cargo", "run", "--quiet", "--locked", "-p", "hoard-uniffi-bindgen", "--",
                "generate", abiDir.resolve(libraryFile.get()).absolutePath,
                "--language", "kotlin", "--no-format", "--out-dir", out.absolutePath,
            )
        }
    }
}

aboutLibraries {
    collect {
        // The Rust crates' entries, relative to this module (docs/design/tooling.md).
        configPath = file("aboutlibraries")
    }
}

/**
 * Copies the repository's two licence texts into assets, for the Licence screen to read
 * offline (docs/design/android-screens.md, "About Hoard").
 */
abstract class CopyLicences : DefaultTask() {
    @get:InputFile
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val mit: RegularFileProperty

    @get:InputFile
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val apache: RegularFileProperty

    @get:OutputDirectory
    abstract val outputDir: DirectoryProperty

    @TaskAction
    fun copy() {
        val out = outputDir.get().asFile.resolve("licences")
        out.deleteRecursively()
        out.mkdirs()
        mit.get().asFile.copyTo(out.resolve("MIT.txt"))
        apache.get().asFile.copyTo(out.resolve("Apache-2.0.txt"))
    }
}

// What the core's build reads: the workspace manifests, the toolchain pin, cargo's
// configuration, the version, and the crates the app compiles: hoard-core and the workspace crates
// it is meant to depend on (docs/design/core.md). The same crates make CI's `android`
// job run (.github/scripts/changed-areas.sh).
val coreSources = fileTree(rustWorkspace) {
    include(
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        "VERSION",
        ".cargo/**",
        "crates/hoard-core/**",
        "crates/hoard-api/**",
        "crates/hoard-query/**",
        "crates/hoard-pipe/**",
    )
}

// The binding generator also reads its own crate.
val bindgenSources = coreSources + fileTree(rustWorkspace) { include("crates/hoard-uniffi-bindgen/**") }

androidComponents {
    onVariants { variant ->
        val name = variant.name.replaceFirstChar { it.uppercase() }
        val httpTesting = variant.buildType == "httpTesting"
        val coreFeatures = if (httpTesting) listOf("http-testing") else emptyList()

        val licences = tasks.register<CopyLicences>("copyLicences$name") {
            mit.set(rustWorkspace.file("LICENSE-MIT"))
            apache.set(rustWorkspace.file("LICENSE-APACHE"))
        }
        variant.sources.assets!!.addGeneratedSourceDirectory(licences, CopyLicences::outputDir)

        val cargoNdk = tasks.register<CargoNdkBuild>("cargoNdk$name") {
            sources.from(coreSources)
            workspaceDir.set(rustWorkspace)
            cargoPackage.set("hoard-core")
            abis.set(targetAbis)
            features.set(coreFeatures)
            apiLevel.set(android.defaultConfig.minSdk!!)
            ndkVersion.set(android.ndkVersion)
            ndkDir.set(androidComponents.sdkComponents.ndkDirectory)
        }
        variant.sources.jniLibs!!.addGeneratedSourceDirectory(cargoNdk, CargoNdkBuild::outputDir)

        val bindgen = tasks.register<UniffiBindgen>("uniffiBindgen$name") {
            sources.from(bindgenSources)
            workspaceDir.set(rustWorkspace)
            jniLibs.set(cargoNdk.flatMap { it.outputDir })
            libraryFile.set("libhoard_core.so")
        }
        variant.sources.kotlin!!.addGeneratedSourceDirectory(bindgen, UniffiBindgen::outputDir)

        if (httpTesting) {
            // One test class runs the contract suite on the JVM and on a device.
            val contractTest = "src/contractTest/kotlin"
            val cargoHost = tasks.register<CargoHostBuild>("cargoHost$name") {
                sources.from(coreSources)
                workspaceDir.set(rustWorkspace)
                cargoPackage.set("hoard-core")
                features.set(coreFeatures)
                libraryFile.set("libhoard_core.so")
                cargoTargetDir.set(providers.environmentVariable("CARGO_TARGET_DIR"))
                outputDir.set(layout.buildDirectory.dir("rustHost/${variant.name}"))
            }
            variant.hostTests[HostTestBuilder.UNIT_TEST_TYPE]?.let { unitTest ->
                unitTest.sources.kotlin!!.addStaticSourceDirectory(contractTest)
                unitTest.configureTestTask { test ->
                    test.jvmArgumentProviders.add(JnaLibraryPath(cargoHost.flatMap { it.outputDir }))
                    test.testLogging { events("passed", "skipped", "failed") }
                }
            }
            variant.deviceTests[DeviceTestBuilder.ANDROID_TEST_TYPE]?.sources?.kotlin?.addStaticSourceDirectory(contractTest)
        }
    }
}
