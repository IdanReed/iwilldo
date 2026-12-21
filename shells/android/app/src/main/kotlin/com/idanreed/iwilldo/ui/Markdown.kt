package com.idanreed.iwilldo.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp

/*
 * Light Markdown rendering (PLAN §1 "Rich text": Markdown as plain text,
 * rendered on display, edited as text). Inline: **bold**, *italic* /
 * _italic_, `code`, ~~strike~~, [text](url) (shown as text). Blocks (the
 * description): paragraphs, # headings, - / * / 1. list items, > quotes.
 */

/** [text]'s inline Markdown as styled text; [link] colours link texts. */
fun inlineMarkdown(text: String, link: Color = Color.Unspecified): AnnotatedString =
    buildAnnotatedString { appendInline(text, link) }

private fun AnnotatedString.Builder.appendInline(text: String, link: Color) {
    var i = 0
    while (i < text.length) {
        val rest = text.substring(i)
        val span =
            when {
                rest.startsWith("**") -> delimited(text, i, "**")?.let { it to SpanStyle(fontWeight = FontWeight.Bold) }
                rest.startsWith("~~") -> delimited(text, i, "~~")?.let { it to SpanStyle(textDecoration = TextDecoration.LineThrough) }
                rest.startsWith("`") -> delimited(text, i, "`")?.let { it to SpanStyle(fontFamily = FontFamily.Monospace) }
                rest.startsWith("*") || rest.startsWith("_") ->
                    delimited(text, i, rest.substring(0, 1))?.let { it to SpanStyle(fontStyle = FontStyle.Italic) }
                rest.startsWith("[") -> linkAt(text, i)?.let { (end, label) -> (end to label) to SpanStyle(color = link) }
                else -> null
            }
        if (span == null) {
            append(text[i])
            i++
            continue
        }
        val (range, style) = span
        val (end, inner) = range
        withStyle(style) { if (style.fontFamily == FontFamily.Monospace) append(inner) else appendInline(inner, link) }
        i = end
    }
}

/** `open…open` starting at [start]: (index after it, the inner text), or null if unclosed or empty. */
private fun delimited(text: String, start: Int, open: String): Pair<Int, String>? {
    val from = start + open.length
    val close = text.indexOf(open, from)
    if (close <= from) return null
    val inner = text.substring(from, close)
    // `2 * 3 * 4` is no emphasis: the inner text can't start or end with a space.
    if (inner.first().isWhitespace() || inner.last().isWhitespace()) return null
    return close + open.length to inner
}

/** `[label](url)` at [start]: (index after it, the label). */
private fun linkAt(text: String, start: Int): Pair<Int, String>? {
    val close = text.indexOf("](", start)
    if (close < 0) return null
    val end = text.indexOf(')', close)
    if (end < 0) return null
    return end + 1 to text.substring(start + 1, close)
}

/** One block of a description. */
sealed interface MdBlock {
    data class Heading(val level: Int, val text: String) : MdBlock

    data class Item(val marker: String, val text: String) : MdBlock

    data class Quote(val text: String) : MdBlock

    data class Paragraph(val text: String) : MdBlock
}

/** [text] split into blocks (consecutive plain lines join into one paragraph). */
fun markdownBlocks(text: String): List<MdBlock> {
    val blocks = ArrayList<MdBlock>()
    val paragraph = ArrayList<String>()
    fun flush() {
        if (paragraph.isNotEmpty()) blocks += MdBlock.Paragraph(paragraph.joinToString(" "))
        paragraph.clear()
    }
    val ordered = Regex("^(\\d+)[.)]\\s+(.*)$")
    for (raw in text.lines()) {
        val line = raw.trimEnd()
        val trimmed = line.trimStart()
        when {
            trimmed.isEmpty() -> flush()
            trimmed.startsWith("#") && trimmed.trimStart('#').startsWith(" ") -> {
                flush()
                val level = trimmed.takeWhile { it == '#' }.length.coerceAtMost(3)
                blocks += MdBlock.Heading(level, trimmed.trimStart('#').trim())
            }
            trimmed.startsWith("- ") || trimmed.startsWith("* ") || trimmed.startsWith("+ ") -> {
                flush()
                blocks += MdBlock.Item("•", trimmed.substring(2).trim())
            }
            ordered.matches(trimmed) -> {
                flush()
                val m = ordered.find(trimmed)!!
                blocks += MdBlock.Item("${m.groupValues[1]}.", m.groupValues[2])
            }
            trimmed.startsWith(">") -> {
                flush()
                blocks += MdBlock.Quote(trimmed.removePrefix(">").trim())
            }
            else -> paragraph += trimmed
        }
    }
    flush()
    return blocks
}

/** A description, rendered. */
@Composable
fun MarkdownText(text: String, modifier: Modifier = Modifier) {
    val link = MaterialTheme.colorScheme.primary
    Column(modifier, verticalArrangement = Arrangement.spacedBy(4.dp)) {
        for (block in markdownBlocks(text)) {
            when (block) {
                is MdBlock.Heading ->
                    Text(
                        inlineMarkdown(block.text, link),
                        style =
                            when (block.level) {
                                1 -> MaterialTheme.typography.titleLarge
                                2 -> MaterialTheme.typography.titleMedium
                                else -> MaterialTheme.typography.titleSmall
                            },
                    )
                is MdBlock.Item ->
                    Row {
                        Text(block.marker, modifier = Modifier.padding(end = 6.dp), style = MaterialTheme.typography.bodyMedium)
                        Text(inlineMarkdown(block.text, link), style = MaterialTheme.typography.bodyMedium)
                    }
                is MdBlock.Quote ->
                    Text(
                        inlineMarkdown(block.text, link),
                        style = MaterialTheme.typography.bodyMedium.copy(fontStyle = FontStyle.Italic),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(start = 12.dp),
                    )
                is MdBlock.Paragraph -> Text(inlineMarkdown(block.text, link), style = MaterialTheme.typography.bodyMedium)
            }
        }
    }
}
