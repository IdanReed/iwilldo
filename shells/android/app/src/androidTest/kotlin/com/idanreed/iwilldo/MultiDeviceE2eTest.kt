package com.idanreed.iwilldo

import android.os.Bundle
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.idanreed.iwilldo.core.Core
import com.idanreed.iwilldo.effects.AppAuthSignIn
import com.idanreed.iwilldo.shared.CommandId
import com.idanreed.iwilldo.shared.DialogEvent
import com.idanreed.iwilldo.shared.DialogVm
import com.idanreed.iwilldo.shared.DropAt
import com.idanreed.iwilldo.shared.Edge
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.ListRef
import com.idanreed.iwilldo.shared.NavEvent
import com.idanreed.iwilldo.shared.OverlayVm
import com.idanreed.iwilldo.shared.Phase
import com.idanreed.iwilldo.shared.PointerEvent
import com.idanreed.iwilldo.shared.RowKind
import com.idanreed.iwilldo.shared.RowRef
import com.idanreed.iwilldo.shared.RowVm
import com.idanreed.iwilldo.shared.RuleEnd
import com.idanreed.iwilldo.shared.RuleFreq
import com.idanreed.iwilldo.shared.RuleSpec
import com.idanreed.iwilldo.shared.SettingsEvent
import com.idanreed.iwilldo.shared.Source
import com.idanreed.iwilldo.shared.SyncState
import com.idanreed.iwilldo.shared.ViewModel
import java.io.File
import java.time.LocalDate
import org.junit.After
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The phone in T3's multi-device sync e2e (`nix/e2e.nix`, docs/e2e.md):
 * the real app on the emulator, signed in to the host's server as alice
 * (dev-oidc through the test APK's stand-in browser), next to testkit
 * devices, the real TUI and the real GUI, all editing one space. It follows
 * the plan of `crates/testkit/src/bin/iwilldo-e2e/plan.rs`: it creates its
 * two tasks, reports (instrumentation status `seen=<title>@<ms>`) when each
 * of the others' tasks arrives live, then toggles and moves "Gui garlic",
 * trashes and restores "Bob dill" and makes the template "Laptop kale"
 * repeat every 2 days, waits until it shows everyone's final state and the
 * host's last task, syncs, and leaves a copy of its replica
 * (`files/e2e-replica.db`, taken with the core closed) for the host to
 * compare with the server's.
 *
 * Edits go to the core as the screens send them (the gestures themselves
 * are covered by the other suites). Runs only when the host passes
 * `multiDevice=1`, `syncServer`, `devOidcIssuer` and `today` (the host's
 * date: the plan's days count from it).
 */
@RunWith(AndroidJUnit4::class)
class MultiDeviceE2eTest {
    @get:Rule val compose = createEmptyComposeRule()

    @get:Rule val failures = FailureShots()

    private val args = InstrumentationRegistry.getArguments()
    private val multiDevice = args.getString("multiDevice") == "1"
    private val issuer: String? = args.getString("devOidcIssuer")
    private val server: String? = args.getString("syncServer")
    private val today: String? = args.getString("today")
    private var scenario: ActivityScenario<MainActivity>? = null

    @Before
    fun launch() {
        assumeTrue(
            "runs only in verify-e2e's multi-device step (nix/e2e.nix)",
            multiDevice && issuer != null && server != null && today != null,
        )
        freshDevice()
        File(context().filesDir, REPLICA_COPY).delete()
        app.signIn.testBrowser =
            AppAuthSignIn.TestBrowser(loginHint = "alice", browserPackage = InstrumentationRegistry.getInstrumentation().context.packageName)
        scenario = ActivityScenario.launch(MainActivity::class.java)
    }

    @After
    fun close() {
        scenario?.close()
        if (multiDevice) {
            app.signIn.testBrowser = null
            freshDevice()
        }
    }

    @Test
    fun editsSyncWithEveryOtherShell() {
        status("clock", System.currentTimeMillis().toString())
        compose.awaitCore(timeout = 60_000) { it.phase != Phase.LOADING }
        core().update(Event.Settings(SettingsEvent.SetServer(server!!, issuer!!)))
        core().update(Event.Settings(SettingsEvent.SignIn))
        compose.awaitCore(timeout = 60_000) { it.space != null && it.plan.days.isNotEmpty() }
        status("signedIn", System.currentTimeMillis().toString())

        // Phase 1: its two tasks, today; everyone else's arrive live.
        for (title in MINE) core().update(Event.Capture("$title @${day(0)}"))
        val seen = mutableSetOf<String>()
        compose.waitOrShot("every participant's tasks", PHASE_MS) {
            val titles = titles(vm())
            for (title in OTHERS) {
                if (title in titles && seen.add(title)) status("seen", "$title@${System.currentTimeMillis()}")
            }
            seen.size == OTHERS.size
        }
        status("phase1", System.currentTimeMillis().toString())

        // Phase 2: its edits.
        core().update(Event.Pointer(PointerEvent.Drop(listOf(row("Gui garlic")), DropAt.List(ListRef.Day(day(2)), Edge.BOTTOM))))
        compose.awaitCore { vm -> dayRows(vm, day(2)).any { it.title == "Gui garlic" } }
        core().update(Event.Pointer(PointerEvent.ToggleDone(row("Gui garlic"))))
        compose.awaitCore { vm -> rows("Gui garlic", vm).any { it.done } }

        core().update(Event.Pointer(PointerEvent.Run(row("Bob dill"), CommandId.TRASH)))
        compose.awaitCore { vm -> rows("Bob dill", vm).isEmpty() }
        core().update(Event.Command(CommandId.OPENTRASH))
        compose.awaitCore { vm -> trashRow("Bob dill", vm) != null }
        core().update(Event.Pointer(PointerEvent.Run(trashRow("Bob dill", vm())!!, CommandId.RESTOREFROMTRASH)))
        compose.awaitCore { vm -> trashRow("Bob dill", vm) == null }
        core().update(Event.Command(CommandId.ESCAPE))
        compose.awaitCore { vm -> vm.overlay == null && rows("Bob dill", vm).isNotEmpty() }

        core().update(Event.Nav(NavEvent.SelectSource(Source.Inbox)))
        compose.awaitCore { vm -> templateRow(vm) != null }
        core().update(Event.Pointer(PointerEvent.Run(templateRow(vm())!!, CommandId.CONVERTTOTEMPLATE)))
        compose.awaitCore { it.dialog is DialogVm.Rule }
        core().update(Event.Dialog(DialogEvent.Rule(RuleSpec(RuleFreq.DAILY, 2u, listOf(), null, null, RuleEnd.Never))))
        compose.awaitCore { it.dialog == null }
        status("phase2", System.currentTimeMillis().toString())

        // Phase 3: everyone's edits, then the host's last task.
        compose.waitOrShot("the final state", PHASE_MS) { vm().let { problems(it).isEmpty() && MARKER in titles(it) } }
        core().update(Event.Settings(SettingsEvent.SyncNow))
        compose.awaitCore(timeout = 60_000) { it.sync.state == SyncState.IDLE && it.sync.pending == 0u }
        status("final", System.currentTimeMillis().toString())
        // The replica as the core left it (closed: every write in the file).
        relaunchProcess {
            File(Core.databasePath(context())).copyTo(File(context().filesDir, REPLICA_COPY), overwrite = true)
        }
        status("replica", File(context().filesDir, REPLICA_COPY).absolutePath)
    }

    private fun day(n: Long): String = LocalDate.parse(today!!).plusDays(n).toString()

    private fun status(key: String, value: String) {
        InstrumentationRegistry.getInstrumentation().sendStatus(STATUS_CODE, Bundle().apply { putString(key, value) })
    }

    private fun dayRows(vm: ViewModel, date: String): List<RowVm> =
        vm.plan.days.filter { it.date == date }.flatMap { it.list.rows + it.list.done }

    /** Every task row of the plan and the sources pane. */
    private fun allRows(vm: ViewModel): List<RowVm> =
        (vm.plan.days.flatMap { it.list.rows + it.list.done } + vm.sources.lists.flatMap { it.rows + it.done })
            .filter { it.kind == RowKind.TASK }

    private fun rows(title: String, vm: ViewModel): List<RowVm> = allRows(vm).filter { it.title == title }

    private fun titles(vm: ViewModel): Set<String> = allRows(vm).map { it.title }.toSet()

    private fun row(title: String): RowRef = rows(title, vm()).first().row

    private fun trashRow(title: String, vm: ViewModel): RowRef? =
        (vm.overlay as? OverlayVm.Trash)?.rows?.firstOrNull { it.title == title }?.row

    private fun templateRow(vm: ViewModel): RowRef? =
        vm.sources.lists.flatMap { it.rows + it.done }.firstOrNull { it.kind == RowKind.TEMPLATE && it.title == TEMPLATE }?.row

    /** How the plan differs from everyone's final state (empty when it shows it). */
    private fun problems(vm: ViewModel): List<String> =
        FINAL.mapNotNull { (title, end) ->
            val found = vm.plan.days.flatMap { d -> (d.list.rows + d.list.done).filter { it.title == title }.map { d.date to it.done } }
            when (end) {
                null -> if (found.isEmpty()) null else "$title: still shown"
                else -> if (found == listOf(day(end.first.toLong()) to end.second)) null else "$title: $found"
            }
        }

    companion object {
        const val REPLICA_COPY = "e2e-replica.db"
        const val STATUS_CODE = 7
        const val PHASE_MS = 240_000L
        const val TEMPLATE = "Laptop kale"
        const val MARKER = "Laptop zucchini"
        val MINE = listOf("Android ice", "Android jam")
        val OTHERS =
            listOf(
                "Laptop anchovy", "Laptop basil", "Bob cabbage", "Bob dill", "Tui eggplant",
                "Tui fennel", "Gui garlic", "Gui hummus", TEMPLATE,
            )

        /** Title → (days from today, done), or null when trashed. */
        val FINAL: List<Pair<String, Pair<Int, Boolean>?>> =
            listOf(
                "Laptop anchovy" to (1 to false),
                "Laptop basil" to null,
                "Bob cabbage" to (0 to true),
                "Bob dill" to (0 to false),
                "Tui eggplant" to (0 to true),
                "Tui fennel" to (3 to true),
                "Gui garlic" to (2 to true),
                "Gui hummus" to (1 to false),
                "Android ice" to (2 to false),
                "Android jam" to null,
            )
    }
}
