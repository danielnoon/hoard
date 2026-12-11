package dev.beaw.hoard.ui.about

import org.junit.Assert.assertEquals
import org.junit.Test

/** The licence screen joins the files' hard-wrapped lines. */
class LicenceTextTest {
    @Test
    fun lines_inside_a_paragraph_are_joined_and_a_blank_line_ends_it() {
        val text = "MIT License\n\nCopyright (c) Someone\n\nPermission is hereby granted, free of charge, to any person\nobtaining a copy of this software and\nassociated files.\n"
        assertEquals(
            "MIT License\n\nCopyright (c) Someone\n\nPermission is hereby granted, free of charge, to any person obtaining a copy of this software and associated files.",
            reflowLicence(text),
        )
    }

    @Test
    fun numbered_and_lettered_items_and_short_indented_lines_keep_their_own_lines() {
        val text = """
            |                                 Apache License
            |                           Version 2.0, January 2004
            |
            |   4. Redistribution. You may reproduce and distribute copies of the
            |      Work or Derivative Works thereof in any medium, provided that
            |      You meet the following conditions:
            |
            |      (a) You must give any other recipients of the Work or
            |          Derivative Works a copy of this License; and
            |
            |      (b) You must cause any modified files to carry prominent notices
            |          stating that You changed the files; and
        """.trimMargin()
        assertEquals(
            listOf(
                "                                 Apache License\n                           Version 2.0, January 2004",
                "   4. Redistribution. You may reproduce and distribute copies of the Work or Derivative Works thereof in any medium, provided that You meet the following conditions:",
                "      (a) You must give any other recipients of the Work or Derivative Works a copy of this License; and",
                "      (b) You must cause any modified files to carry prominent notices stating that You changed the files; and",
            ).joinToString("\n\n"),
            reflowLicence(text),
        )
    }

    @Test
    fun an_item_that_follows_text_without_a_blank_line_starts_its_own_line() {
        assertEquals("You may:\n(a) copy it;\n(b) change it.", reflowLicence("You may:\n(a) copy it;\n(b) change it."))
    }
}
