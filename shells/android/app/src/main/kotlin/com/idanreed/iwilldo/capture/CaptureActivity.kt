package com.idanreed.iwilldo.capture

import android.app.Activity
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.service.quicksettings.TileService
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.lifecycle.lifecycleScope
import com.idanreed.iwilldo.IWillDoApp
import com.idanreed.iwilldo.shared.CommandId
import com.idanreed.iwilldo.shared.EditEvent
import com.idanreed.iwilldo.shared.EditKind
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.NavEvent
import com.idanreed.iwilldo.shared.ViewModel
import com.idanreed.iwilldo.ui.EditorHost
import com.idanreed.iwilldo.ui.IWillDoTheme
import com.idanreed.iwilldo.ui.ToastBar
import com.idanreed.iwilldo.ui.Scrim
import com.idanreed.iwilldo.ui.captureSheet
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Quick capture over whatever is on screen (PLAN §5): the Quick Settings
 * tile and the widget's add button open it. It asks the app's core for its
 * quick add (`CommandId.QuickAdd`) and shows it as the capture sheet: a
 * name and, if wanted, a day and a place. The dialog closes once the editor does (submitted or
 * cancelled), showing the core's "Added …" as a toast.
 */
class CaptureActivity : ComponentActivity() {
    private val app get() = application as IWillDoApp

    /** The toast showing when the dialog opened (not this capture's answer). */
    private var toastBefore: UInt? = null
    private var cancelled = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        toastBefore = app.core.view.value.toast?.id
        if (savedInstanceState == null) app.core.update(Event.Command(CommandId.QUICKADD))
        setContent {
            val core = app.core
            val vm = core.viewState
            var opened by remember { mutableStateOf(false) }
            val editing = vm.editing?.takeIf { it.kind == EditKind.CAPTURE }
            LaunchedEffect(editing != null) {
                if (editing != null) opened = true else if (opened) finishWithToast()
            }
            val cancel = {
                cancelled = true
                core.update(Event.Edit(EditEvent.Cancel))
            }
            // Back closes the sheet's open date picker first, then the sheet.
            val picking = captureSheet(vm)?.picker != null
            BackHandler {
                when {
                    picking -> core.update(Event.Nav(NavEvent.Back))
                    editing != null -> cancel()
                    else -> finish()
                }
            }
            CaptureContent(vm, core::update) { if (editing != null) cancel() else finish() }
        }
    }

    /** The core's answer ("Added …", or why not) as a system toast, then close. */
    private fun finishWithToast() {
        if (cancelled) {
            finish()
            return
        }
        val core = app.core
        lifecycleScope.launch {
            val toast = withTimeoutOrNull(1_000) { core.view.first { it.toast != null && it.toast?.id != toastBefore } }?.toast
            toast?.let { Toast.makeText(applicationContext, it.message, Toast.LENGTH_SHORT).show() }
            finish()
        }
    }

    companion object {
        fun intent(activity: Activity) = Intent(activity, CaptureActivity::class.java)

        /** Starts it from the Quick Settings tile, collapsing the shade. */
        fun startFromTile(tile: TileService) {
            val intent = Intent(tile, CaptureActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                val pending =
                    android.app.PendingIntent.getActivity(
                        tile,
                        0,
                        intent,
                        android.app.PendingIntent.FLAG_IMMUTABLE or android.app.PendingIntent.FLAG_UPDATE_CURRENT,
                    )
                tile.startActivityAndCollapse(pending)
            } else {
                @Suppress("DEPRECATION")
                tile.startActivityAndCollapse(intent)
            }
        }
    }
}

/**
 * The capture dialog's content: the core's capture sheet over a scrim; a tap outside is [onOutside] (cancel).
 */
@Composable
fun CaptureContent(vm: ViewModel, send: (Event) -> Unit, autoFocus: Boolean = true, onOutside: () -> Unit) {
    val editing = vm.editing?.takeIf { it.kind == EditKind.CAPTURE }
    IWillDoTheme(vm.theme, surface = false) {
        Box(Modifier.fillMaxSize().semantics { testTagsAsResourceId = true }.testTag("capture-screen")) {
            Scrim(Modifier.fillMaxSize().testTag("capture-scrim"), onOutside)
            Column(Modifier.align(Alignment.BottomCenter).statusBarsPadding(), horizontalAlignment = Alignment.CenterHorizontally) {
                ToastBar(vm.toast, send)
                if (editing != null) {
                    EditorHost(editing, vm.dialog, send, autoFocus = autoFocus)
                }
            }
        }
    }
}

/** The Quick Settings tile "Add task": opens [CaptureActivity]. */
class CaptureTileService : TileService() {
    override fun onClick() {
        super.onClick()
        if (isLocked) unlockAndRun { CaptureActivity.startFromTile(this) } else CaptureActivity.startFromTile(this)
    }
}

/**
 * The share target (PLAN §5 quick capture): text shared from another app
 * becomes one `Event.Capture`; the core parses it (plain text lands in the
 * Inbox) and its "Added …" shows as a toast. A shared link's subject comes
 * first, and lines are joined, since a capture is one line.
 */
class ShareActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val text = captureText(intent)
        if (savedInstanceState != null || text == null) {
            finish()
            return
        }
        val core = (application as IWillDoApp).core
        val before = core.view.value.toast?.id
        core.update(Event.Capture(text))
        lifecycleScope.launch {
            val toast = withTimeoutOrNull(3_000) { core.view.first { it.toast != null && it.toast?.id != before } }?.toast
            Toast.makeText(applicationContext, toast?.message ?: "Sent to IWillDo", Toast.LENGTH_SHORT).show()
            finish()
        }
    }

    companion object {
        /** The capture line for a share intent, or null when it carries no text. */
        fun captureText(intent: Intent?): String? {
            if (intent?.action != Intent.ACTION_SEND) return null
            val subject = intent.getStringExtra(Intent.EXTRA_SUBJECT)?.trim().orEmpty()
            val body = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()?.trim().orEmpty()
            return joinShared(subject, body)
        }

        fun joinShared(subject: String, body: String): String? {
            val parts = listOf(subject, body).filter { it.isNotEmpty() }.distinct()
            if (parts.isEmpty()) return null
            return parts.joinToString(" ").lines().map { it.trim() }.filter { it.isNotEmpty() }.joinToString(" ")
        }
    }
}
