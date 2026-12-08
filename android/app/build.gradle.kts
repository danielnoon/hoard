import javax.inject.Inject
import org.gradle.process.ExecOperations

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

// -Pabis=arm64-v8a,x86_64 adds the emulator's ABI. Which ABIs ship is open
// (docs/design/android.md).
val targetAbis = providers.gradleProperty("abis").map { it.split(",") }.getOrElse(listOf("arm64-v8a"))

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
        versionCode = 1
        versionName = "0.0.0"
        ndk { abiFilters += targetAbis }
    }

    buildFeatures { compose = true }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.12.00"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.activity:activity-compose:1.13.0")
    // The generated bindings call the Rust library through JNA. The AAR carries
    // libjnidispatch.so for Android.
    implementation("net.java.dev.jna:jna:5.19.1@aar")
}

// ---------------------------------------------------------------------------------
// The Rust core, built into the app by two plain tasks: no third-party Gradle plugin.
// Design: docs/design/android.md, "Building the core in".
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
                    listOf("build", "--release", "--locked", "-p", cargoPackage.get())
            )
        }
    }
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

// The Cargo workspace is the repository root, one level above this Gradle project.
val rustWorkspace = rootProject.layout.projectDirectory.dir("..")

// What the core's build reads: the workspace manifests, the toolchain pin, cargo's
// configuration, and the crates the app compiles: hoard-core and the workspace crates
// it is meant to depend on (docs/design/core.md). The same crates make CI's `android`
// job run (.github/scripts/changed-areas.sh).
val coreSources = fileTree(rustWorkspace) {
    include(
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        ".cargo/**",
        "crates/hoard-core/**",
        "crates/hoard-api/**",
        "crates/hoard-query/**",
    )
}

// The binding generator also reads its own crate.
val bindgenSources = coreSources + fileTree(rustWorkspace) { include("crates/hoard-uniffi-bindgen/**") }

androidComponents {
    onVariants { variant ->
        val name = variant.name.replaceFirstChar { it.uppercase() }

        val cargoNdk = tasks.register<CargoNdkBuild>("cargoNdk$name") {
            sources.from(coreSources)
            workspaceDir.set(rustWorkspace)
            cargoPackage.set("hoard-core")
            abis.set(targetAbis)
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
    }
}
