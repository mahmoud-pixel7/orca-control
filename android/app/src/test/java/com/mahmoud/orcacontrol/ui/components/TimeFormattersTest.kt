package com.mahmoud.orcacontrol.ui.components

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Calendar
import java.util.Locale

class TimeFormattersTest {
    private fun ts(year: Int, monthZeroBased: Int, day: Int, hour: Int, minute: Int): Long =
        Calendar.getInstance(Locale.US).apply {
            set(year, monthZeroBased, day, hour, minute, 0)
            set(Calendar.MILLISECOND, 0)
        }.timeInMillis

    @Test
    fun resetSmartShowsTodayTomorrowAndWeekdayDate() {
        val now = ts(2026, Calendar.JANUARY, 2, 10, 0)
        val sameDay = ts(2026, Calendar.JANUARY, 2, 15, 30)
        val tomorrow = ts(2026, Calendar.JANUARY, 3, 9, 15)
        val nextWeek = ts(2026, Calendar.JANUARY, 6, 12, 55)

        val sToday = fmtResetSmart(sameDay, "Today", "Tomorrow", nowMs = now, locale = Locale.US)
        assertTrue("Expected Today prefix, got: $sToday", sToday.startsWith("Today · "))

        val sTomorrow = fmtResetSmart(tomorrow, "Today", "Tomorrow", nowMs = now, locale = Locale.US)
        assertTrue("Expected Tomorrow prefix, got: $sTomorrow", sTomorrow.startsWith("Tomorrow · "))

        val sWeek = fmtResetSmart(nextWeek, "Today", "Tomorrow", nowMs = now, locale = Locale.US)
        assertTrue("Expected weekday + date + time, got: $sWeek", sWeek.contains("Tue") && sWeek.contains("6") && sWeek.contains("Jan"))
    }

    @Test
    fun dayDividerAndKeyDistinguishCalendarDays() {
        val now = ts(2026, Calendar.JANUARY, 5, 18, 0)
        val today = ts(2026, Calendar.JANUARY, 5, 9, 0)
        val yesterday = ts(2026, Calendar.JANUARY, 4, 22, 0)
        val older = ts(2026, Calendar.JANUARY, 1, 14, 0)

        assertEquals(dayKey(now, Locale.US), dayKey(today, Locale.US))
        assertNotEquals(dayKey(now, Locale.US), dayKey(yesterday, Locale.US))
        assertEquals("Today", fmtDayDivider(today, "Today", "Yesterday", nowMs = now, locale = Locale.US))
        assertEquals("Yesterday", fmtDayDivider(yesterday, "Today", "Yesterday", nowMs = now, locale = Locale.US))
        val olderStr = fmtDayDivider(older, "Today", "Yesterday", nowMs = now, locale = Locale.US)
        assertTrue("Expected formatted date for older day, got: $olderStr", olderStr.contains("Jan") && olderStr.contains("1"))
    }
}
