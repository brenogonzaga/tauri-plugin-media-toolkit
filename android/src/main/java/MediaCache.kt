package com.media_editor

import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException

/**
 * Local copies of `content://` documents, which the muxer and the extractor
 * need as real files. `cleanup_old_cache` in `src/paths.rs` empties the same
 * directory.
 */
internal class MediaCache(private val context: Context) {
    private val directory = File(context.cacheDir, "media-cache")

    /** The path of an existing file holding what [source] points to. */
    fun localPath(source: String): String {
        if (source.startsWith("content://")) return copy(Uri.parse(source))
        val file = File(plainPath(source))
        if (!file.exists()) throw FileNotFoundException("File not found: $source")
        if (!file.canRead()) throw SecurityException("Not allowed to read $source")
        return file.path
    }

    /** Copies a document once for as long as it does not change. */
    @Synchronized
    private fun copy(uri: Uri): String {
        var name: String? = null
        var version = uri.toString()
        context.contentResolver.query(uri, null, null, null, null)?.use { row ->
            if (!row.moveToFirst()) return@use
            fun column(column: String) =
                row.getColumnIndex(column).takeIf { it >= 0 }?.let(row::getString)
            name = column(OpenableColumns.DISPLAY_NAME)
            version += "|${column(OpenableColumns.SIZE)}" +
                "|${column(DocumentsContract.Document.COLUMN_LAST_MODIFIED)}"
        }

        val cached = File(directory, OutputNaming.cached(version, name))
        if (cached.exists()) {
            cached.setLastModified(System.currentTimeMillis())
            return cached.path
        }

        directory.mkdirs()
        val partial = File(directory, OutputNaming.partial(cached.name))
        try {
            val input = context.contentResolver.openInputStream(uri)
                ?: throw IOException("Could not read $uri")
            input.use { from -> partial.outputStream().use { from.copyTo(it) } }
            if (!partial.renameTo(cached)) throw IOException("Could not write $cached")
        } finally {
            partial.delete()
        }
        return cached.path
    }

    companion object {
        /** Strips the `file://` scheme some pickers return. */
        fun plainPath(source: String): String =
            if (source.startsWith("file://")) Uri.parse(source).path ?: source else source
    }
}
