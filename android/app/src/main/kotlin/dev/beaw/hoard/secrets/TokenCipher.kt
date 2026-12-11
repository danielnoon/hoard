package dev.beaw.hoard.secrets

/** Seals and opens a token. The sealed form carries what it needs to be opened, its IV included. */
interface TokenCipher {
    fun encrypt(plain: ByteArray): ByteArray

    /** Throws when [sealed] cannot be opened, as after its key is lost. */
    fun decrypt(sealed: ByteArray): ByteArray
}
