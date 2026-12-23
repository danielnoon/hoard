package dev.beaw.hoard.secrets

import dev.beaw.hoard.core.SecretStore
import dev.beaw.hoard.core.SecretStoreException
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.util.Base64
import java.util.logging.Logger

/**
 * The core's [SecretStore] on Android: each token sealed by [cipher], all of them kept in
 * [file], one line per entry: the key and the sealed token, each in Base64, separated by
 * a space (docs/design/android.md, "Platform pieces").
 *
 * The entries are read once, here, and held in memory. Each change writes the whole file
 * to `<name>.tmp`, renames it over [file] and syncs the directory. A file that does not parse is moved aside
 * to `<name>.damaged` and the store starts empty. A token that cannot be decrypted, as
 * after the Keystore's key is lost, reads as `null`.
 */
class KeystoreSecretStore(
    private val file: File,
    private val cipher: TokenCipher,
    /** Makes the rename durable: syncs the directory that holds [file]. */
    private val syncDirectory: (File) -> Unit = ::fsyncDirectory,
) : SecretStore {

    /** Sealed tokens by key, as in the file. */
    private val entries: MutableMap<String, ByteArray> = load()

    /** Keys whose token could not be decrypted and has been logged. */
    private val reported = HashSet<String>()

    @Synchronized
    override fun get(key: String): String? {
        val sealed = entries[key] ?: return null
        return try {
            String(cipher.decrypt(sealed), Charsets.UTF_8)
        } catch (error: Exception) {
            if (reported.add(key)) {
                log.warning("a token in ${file.name} could not be decrypted, so reads as none: $error")
            }
            null
        }
    }

    @Synchronized
    override fun set(key: String, secret: String) {
        val sealed = try {
            cipher.encrypt(secret.toByteArray(Charsets.UTF_8))
        } catch (error: Exception) {
            throw SecretStoreException.Failed("could not encrypt a token: $error")
        }
        write(entries + (key to sealed))
        entries[key] = sealed
        reported.remove(key)
    }

    @Synchronized
    override fun remove(key: String) {
        if (key !in entries) return
        write(entries - key)
        entries.remove(key)
        reported.remove(key)
    }

    private fun load(): MutableMap<String, ByteArray> {
        val text = try {
            if (!file.exists()) return HashMap()
            file.readText(Charsets.UTF_8)
        } catch (error: IOException) {
            throw SecretStoreException.Failed("could not read ${file.name}: $error")
        }
        return parse(text) ?: run {
            val damaged = File(file.parentFile, "${file.name}.damaged")
            try {
                Files.move(file.toPath(), damaged.toPath(), StandardCopyOption.REPLACE_EXISTING)
            } catch (error: IOException) {
                throw SecretStoreException.Failed("could not move aside ${file.name}: $error")
            }
            log.warning("${file.name} could not be read, so was moved to ${damaged.name}")
            HashMap()
        }
    }

    /** The entries of a file's text, or `null` if it is not one this store wrote. */
    private fun parse(text: String): MutableMap<String, ByteArray>? {
        val parsed = HashMap<String, ByteArray>()
        val decoder = Base64.getDecoder()
        for (line in text.lineSequence().filter { it.isNotEmpty() }) {
            val fields = line.split(' ')
            if (fields.size != 2) return null
            try {
                parsed[String(decoder.decode(fields[0]), Charsets.UTF_8)] = decoder.decode(fields[1])
            } catch (_: IllegalArgumentException) {
                return null
            }
        }
        return parsed
    }

    /** Writes [all] to a temporary file and renames it over [file]. */
    private fun write(all: Map<String, ByteArray>) {
        val encoder = Base64.getEncoder()
        val text = buildString {
            for ((key, sealed) in all) {
                append(encoder.encodeToString(key.toByteArray(Charsets.UTF_8)))
                append(' ')
                append(encoder.encodeToString(sealed))
                append('\n')
            }
        }
        val temporary = File(file.parentFile, "${file.name}.tmp")
        try {
            FileOutputStream(temporary).use { out ->
                out.write(text.toByteArray(Charsets.UTF_8))
                out.fd.sync()
            }
            Files.move(temporary.toPath(), file.toPath(), StandardCopyOption.ATOMIC_MOVE)
            // The rename has happened: the store and the file agree, whatever the sync does.
            syncDirectory(file.parentFile)
        } catch (error: IOException) {
            temporary.delete()
            throw SecretStoreException.Failed("could not write ${file.name}: $error")
        }
    }

    private companion object {
        val log: Logger = Logger.getLogger(KeystoreSecretStore::class.java.name)
    }
}

/** Syncs [directory] to disk so a rename in it survives a power loss; a failure is logged. */
private fun fsyncDirectory(directory: File) {
    try {
        val fd = android.system.Os.open(directory.path, android.system.OsConstants.O_RDONLY, 0)
        try {
            android.system.Os.fsync(fd)
        } finally {
            android.system.Os.close(fd)
        }
    } catch (error: android.system.ErrnoException) {
        Logger.getLogger(KeystoreSecretStore::class.java.name)
            .warning("could not sync ${directory.name}: $error")
    }
}
