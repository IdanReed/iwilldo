package com.idanreed.iwilldo.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.FloatingActionButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDrawerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.idanreed.iwilldo.plan.LocalPaneDrag
import com.idanreed.iwilldo.plan.PaneDrag
import com.idanreed.iwilldo.plan.PaneDragOverlay
import com.idanreed.iwilldo.shared.CommandId
import com.idanreed.iwilldo.shared.EditEvent
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.MobileTab
import com.idanreed.iwilldo.shared.NavEvent
import com.idanreed.iwilldo.shared.Phase
import com.idanreed.iwilldo.shared.SettingsEvent
import com.idanreed.iwilldo.shared.ViewModel
import kotlin.math.roundToInt
import kotlinx.coroutines.launch

/** Narrower than this is a phone in portrait: one destination at a time. */
val WideLayout = 600.dp

/** Wider than this also keeps the sources' entries on screen. */
val WideEntries = 900.dp

/** With the detail open, the entries keep their column only from this width (else four panes are cramped: T5 D8). */
val WideEntriesWithDetail = 1200.dp

/**
 * Whether a wide layout [width] dp wide shows the sources' entries as a
 * column (else they are behind the menu button): from [WideEntries], or
 * from [WideEntriesWithDetail] while the detail is open.
 */
fun entriesColumn(vm: ViewModel, width: Dp): Boolean {
    val detail = vm.layout.detailVisible && vm.detail != null
    return width >= (if (detail) WideEntriesWithDetail else WideEntries)
}

/**
 * The whole app for one view model: the theme, the phase (loading,
 * welcome, ready), the destinations or the panes, the detail, overlays,
 * the editor, dialogs and the toast. Everything it shows is the core's;
 * every gesture is one event ([send]). System back is `NavEvent.Back`
 * while the core has something to unwind.
 */
@Composable
fun AppContent(vm: ViewModel, send: (Event) -> Unit, modifier: Modifier = Modifier) {
    // The phone's Sources tab: here, so it outlives overlays, the detail and rotations.
    val selected = vm.sources.selected.toString()
    val nav = rememberSaveable(saver = SourcesNav.Saver) { SourcesNav(listShown = false, seen = selected) }
    // The core selected another source (a tap, a new project, search's "go to"): show its lists.
    LaunchedEffect(selected) {
        if (selected != nav.seen) {
            nav.seen = selected
            nav.listShown = true
        }
    }
    IWillDoTheme(vm.theme) {
        BackHandler(enabled = canGoBack(vm)) { send(Event.Nav(NavEvent.Back)) }
        BoxWithConstraints(modifier.fillMaxSize()) {
            val toastLift = toastLift(vm, wide = maxWidth >= WideLayout)
            val overlay = vm.overlay
            when {
                overlay != null -> OverlayScreen(overlay, vm, send, Modifier.safeDrawingPadding())
                vm.phase == Phase.LOADING -> Loading()
                vm.phase == Phase.WELCOME -> Welcome(vm, send)
                else -> Ready(vm, send, nav)
            }
            if (captureSheet(vm) != null) {
                Scrim(Modifier.fillMaxSize().testTag("capture-scrim")) { send(Event.Edit(EditEvent.Cancel)) }
            }
            // Under the status bar at most, with the keyboard open on a small phone.
            Column(Modifier.align(Alignment.BottomCenter).statusBarsPadding().fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
                ToastBar(vm.toast, send, Modifier.navigationBarsPadding().padding(bottom = toastLift))
                vm.editing?.let { EditorHost(it, vm.dialog, send) }
            }
            DialogHost(vm.dialog, send)
        }
    }
}

/**
 * How far above the bottom the toast sits: over the bottom bar (the tabs and
 * the + button on a phone, select mode's actions), so its Undo is never
 * under the finger that adds a task. Wide layouts have the + in the top bar.
 */
fun toastLift(vm: ViewModel, wide: Boolean): Dp {
    val ready = vm.phase == Phase.READY && vm.space != null && vm.overlay == null && vm.editing == null
    return when {
        !ready -> 0.dp
        !wide && vm.layout.detailVisible && vm.detail != null -> 0.dp
        vm.layout.selectMode -> BottomBarHeight
        wide -> 0.dp
        else -> BottomBarHeight
    }
}

/** The dimmed screen behind quick add: a tap closes the sheet. */
@Composable
fun Scrim(modifier: Modifier = Modifier, onTap: () -> Unit) {
    Box(
        modifier
            .background(Color.Black.copy(alpha = 0.4f))
            .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null, onClickLabel = "Close", onClick = onTap)
    )
}

/** The phone's tab bar (with the + button) and select mode's action bar. */
val BottomBarHeight = 64.dp

/** The + button: the core's quick add ([CaptureSheet]). */
@Composable
fun AddButton(send: (Event) -> Unit, modifier: Modifier = Modifier) {
    FloatingActionButton(
        onClick = { send(Event.Command(CommandId.QUICKADD)) },
        containerColor = MaterialTheme.colorScheme.primary,
        elevation = FloatingActionButtonDefaults.bottomAppBarFabElevation(),
        modifier = modifier.size(48.dp).testTag("add"),
    ) {
        Icon(Icons.Add, contentDescription = "Add a task")
    }
}

/** Whether system back has something for the core to unwind (else it leaves the app). */
fun canGoBack(vm: ViewModel): Boolean =
    vm.editing != null || vm.dialog != null || vm.layout.selectMode || vm.selection.count > 0u || vm.overlay != null ||
        (vm.layout.detailVisible && vm.detail != null)

@Composable
private fun Loading() {
    Box(Modifier.fillMaxSize().testTag("loading"), contentAlignment = Alignment.Center) {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            CircularProgressIndicator()
            Spacer(Modifier.height(12.dp))
            Text("Loading…", style = MaterialTheme.typography.bodyMedium)
        }
    }
}

/** No account and no local data: sign in (debug builds can point at another server first). */
@Composable
private fun Welcome(vm: ViewModel, send: (Event) -> Unit) {
    Box(Modifier.fillMaxSize().safeDrawingPadding().padding(24.dp), contentAlignment = Alignment.Center) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp), modifier = Modifier.widthIn(max = 420.dp)) {
            Text("IWillDo", style = MaterialTheme.typography.headlineMedium, color = MaterialTheme.colorScheme.primary)
            Text(
                "Plan your week, together. Sign in to sync your spaces.",
                style = MaterialTheme.typography.bodyLarge,
                textAlign = TextAlign.Center,
                modifier = Modifier.testTag("welcome"),
            )
            Button(onClick = { send(Event.Settings(SettingsEvent.SignIn)) }, modifier = Modifier.testTag("sign-in")) { Text("Sign in") }
            Text(vm.sync.label, style = MaterialTheme.typography.labelSmall, color = LocalShades.current.muted, modifier = Modifier.testTag("sync-status"))
            TextButton(onClick = { send(Event.Nav(NavEvent.OpenSettings)) }, modifier = Modifier.testTag("welcome-settings")) { Text("Settings") }
        }
    }
}

@Composable
private fun Ready(vm: ViewModel, send: (Event) -> Unit, nav: SourcesNav) {
    if (vm.space == null) {
        // Signed in; the first sync hasn't brought a space yet.
        Column(Modifier.fillMaxSize().safeDrawingPadding()) {
            MainTopBar(vm, send)
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    CircularProgressIndicator()
                    Spacer(Modifier.height(12.dp))
                    Text("Getting your spaces…", modifier = Modifier.testTag("no-space"))
                }
            }
        }
        return
    }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val wide = maxWidth >= WideLayout
        CompositionLocalProvider(LocalFocusShown provides focusShown(vm, wide)) {
            if (wide) Wide(vm, send, entries = entriesColumn(vm, maxWidth)) else Phone(vm, send, nav)
        }
    }
}

/**
 * Whether the core's focused row has its ring: where it says something to a
 * finger, that is beside its open detail (wide layouts), and while there are
 * cut or copied tasks to paste after it.
 */
fun focusShown(vm: ViewModel, wide: Boolean): Boolean =
    (wide && vm.layout.detailVisible && vm.detail != null) || vm.selection.clipboard != null

/**
 * The phone's Sources tab opens on the sources themselves (PLAN §5: "Sources
 * lists each source"); a tap shows that source's lists, with a way back
 * (T5 D2). Which of the two shows is the screen's navigation (as a drawer's
 * open state would be); the selected source is the core's. [seen] is the
 * core's selected source last noticed: a new one shows its lists.
 */
@Stable
class SourcesNav(listShown: Boolean, seen: String) {
    var listShown by mutableStateOf(listShown)
    var seen by mutableStateOf(seen)

    companion object {
        val Saver: Saver<SourcesNav, Any> =
            listSaver(save = { listOf(it.listShown, it.seen) }, restore = { SourcesNav(it[0] as Boolean, it[1] as String) })
    }
}

/** A phone in portrait: Plan or Sources, the detail as its own screen. */
@Composable
private fun Phone(vm: ViewModel, send: (Event) -> Unit, nav: SourcesNav) {
    var listShown by nav::listShown
    val sources = vm.layout.mobileTab == MobileTab.SOURCES
    // System back from a source's lists goes back to the sources, once the core has nothing to unwind.
    BackHandler(enabled = sources && listShown && !canGoBack(vm)) { listShown = false }
    val detail = vm.detail
    if (vm.layout.detailVisible && detail != null) {
        DetailPane(detail, vm.space?.shared == true, send, Modifier.background(LocalShades.current.detail).safeDrawingPadding())
        return
    }
    Column(Modifier.fillMaxSize().safeDrawingPadding()) {
        if (vm.layout.selectMode) SelectTopBar(vm.selection, send) else MainTopBar(vm, send)
        ClipboardBanner(vm.selection, send)
        // The month's grid takes drops from the list under it.
        PaneDragArea(Modifier.weight(1f)) {
            when {
                sources && listShown ->
                    SourceLists(
                        vm,
                        send,
                        Modifier.fillMaxSize(),
                        navigation = {
                            IconButton(onClick = { listShown = false }, modifier = Modifier.testTag("open-sources")) {
                                Icon(Icons.Back, contentDescription = "Sources")
                            }
                        },
                    )
                sources -> SourcesHome(vm, send, onPicked = { listShown = true }, Modifier.fillMaxSize())
                else -> PlanPane(vm, send, Modifier.fillMaxSize())
            }
        }
        if (vm.layout.selectMode) {
            SelectActions(vm.selection, send)
        } else {
            // The Sources tab always opens on the sources.
            Tabs(vm.layout.mobileTab, send, add = vm.editing == null, onSources = { listShown = false })
        }
    }
}

/** Panes with drag between them ([PaneDrag]), and the lifted row over them. */
@Composable
private fun PaneDragArea(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val panes = remember { PaneDrag() }
    CompositionLocalProvider(LocalPaneDrag provides panes) {
        Box(modifier) {
            content()
            PaneDragOverlay(panes)
        }
    }
}

/** The phone's Sources tab: Inbox, Stash and the project tree, and a new project. */
@Composable
private fun SourcesHome(vm: ViewModel, send: (Event) -> Unit, onPicked: () -> Unit, modifier: Modifier = Modifier) {
    Pane(LocalShades.current.tree, modifier) {
        Column(Modifier.fillMaxSize().testTag("sources-home")) {
            PaneHeader {
                Text("Sources", style = MaterialTheme.typography.titleSmall, modifier = Modifier.padding(horizontal = 12.dp).testTag("sources-title"))
            }
            SourceEntries(vm, send, onPicked = onPicked, Modifier.weight(1f))
        }
    }
}

/**
 * The phone's bottom bar: the two destinations and the + button. The + sits
 * in the bar rather than floating over the list, so it never covers a row's
 * calendar button or grip (T5 D7).
 */
@Composable
private fun Tabs(tab: MobileTab, send: (Event) -> Unit, add: Boolean, onSources: () -> Unit) {
    NavigationBar(Modifier.height(BottomBarHeight).testTag("tabs"), containerColor = LocalShades.current.window) {
        NavigationBarItem(
            selected = tab == MobileTab.PLAN,
            onClick = { send(Event.Nav(NavEvent.SetMobileTab(MobileTab.PLAN))) },
            icon = { Icon(Icons.Event, null) },
            label = { Text("Plan") },
            modifier = Modifier.testTag("tab:plan"),
        )
        NavigationBarItem(
            selected = tab == MobileTab.SOURCES,
            onClick = {
                onSources()
                send(Event.Nav(NavEvent.SetMobileTab(MobileTab.SOURCES)))
            },
            icon = { Icon(Icons.Project, null) },
            label = { Text("Sources") },
            modifier = Modifier.testTag("tab:sources"),
        )
        if (add) {
            Box(Modifier.fillMaxHeight().padding(horizontal = 20.dp), contentAlignment = Alignment.Center) { AddButton(send) }
        }
    }
}

/**
 * Tablets and landscape (PLAN §5): the desktop's panes, the sources (with
 * their entries when there is room, else behind the menu) on the left, the
 * plan on the right with the core's share of the width (docs/layout.md "The
 * split"), and the detail as a side panel outside the split.
 */
@Composable
private fun Wide(vm: ViewModel, send: (Event) -> Unit, entries: Boolean) {
    val drawer = rememberDrawerState(DrawerValue.Closed)
    val scope = rememberCoroutineScope()
    // The core's layout: zen, or the sources pane turned off, leaves the plan
    // (and the detail) alone; the menu turns the sources back on (T5 D18).
    val sources = vm.layout.sourcesVisible
    val entries = entries && sources
    ModalNavigationDrawer(
        drawerState = drawer,
        gesturesEnabled = sources && !entries,
        drawerContent = {
            if (sources && !entries) {
                ModalDrawerSheet(Modifier.width(300.dp), drawerContainerColor = LocalShades.current.tree) {
                    SourceEntries(vm, send, onPicked = { scope.launch { drawer.close() } }, Modifier.fillMaxHeight())
                }
            }
        },
    ) {
        Column(Modifier.fillMaxSize().safeDrawingPadding()) {
            if (vm.layout.selectMode) {
                SelectTopBar(vm.selection, send)
            } else {
                // The + is in the top bar here, so it covers no pane (T5 D7).
                MainTopBar(vm, send, add = vm.editing == null, wide = true)
            }
            ClipboardBanner(vm.selection, send)
            PaneDragArea(Modifier.weight(1f)) {
                BoxWithConstraints(Modifier.fillMaxSize()) {
                    val detail = vm.detail.takeIf { vm.layout.detailVisible }
                    val split = if (detail != null) maxWidth - DetailWidth else maxWidth
                    // Too narrow for both sides beside the detail: the plan stays.
                    val both = sources && split >= MinLists + SplitDividerWidth + MinPlan
                    val left = if (entries) EntriesWidth + MinLists else MinLists
                    // The divider's place while it is dragged (the core has it after the release).
                    var dragged by remember(vm.layout.planShare, vm.plan.mode) { mutableStateOf<Dp?>(null) }
                    val kept = planWidth(split, split * vm.layout.planShare.toInt() / 100, left)
                    val width = dragged?.let { planWidth(split, it, left) } ?: kept
                    Row(Modifier.fillMaxSize()) {
                        if (both) {
                            if (entries) {
                                SourceEntries(vm, send, onPicked = {}, Modifier.width(EntriesWidth).fillMaxHeight(), dropTarget = true)
                                PaneDivider()
                            }
                            SourcesAndStash(
                                vm,
                                send,
                                Modifier.weight(1f).fillMaxHeight(),
                                navigation =
                                    if (entries) null
                                    else {
                                        {
                                            IconButton(onClick = { scope.launch { drawer.open() } }, modifier = Modifier.testTag("open-sources")) {
                                                Icon(Icons.Menu, contentDescription = "Sources")
                                            }
                                        }
                                    },
                            )
                            SplitDivider(
                                // From the last step, not from `width`: several steps can come in one frame.
                                onDrag = { dx -> dragged = planWidth(split, (dragged ?: kept) - dx, left) },
                                onRelease = {
                                    val share = dragged?.let { (it / split * 100).roundToInt().coerceIn(15, 85) }
                                    if (share == null || share == vm.layout.planShare.toInt()) dragged = null
                                    else send(Event.Nav(NavEvent.SetPlanShare(share.toUInt())))
                                },
                                onReset = { send(Event.Command(CommandId.RESETSPLIT)) },
                            )
                        }
                        PlanPane(vm, send, (if (both) Modifier.width(width) else Modifier.weight(1f)).fillMaxHeight())
                        if (detail != null) {
                            PaneDivider()
                            DetailPane(detail, vm.space?.shared == true, send, Modifier.width(DetailWidth).fillMaxHeight())
                        }
                    }
                }
            }
            if (vm.layout.selectMode) SelectActions(vm.selection, send)
        }
    }
}

/** The panes' fixed and least widths on a wide layout. */
private val EntriesWidth = 220.dp
private val DetailWidth = 360.dp
private val MinLists = 240.dp
private val MinPlan = 300.dp
private val SplitDividerWidth = 16.dp

/**
 * The plan's width in a split [split] wide when it asks for [wanted]: at
 * least [MinPlan], and never so much that the left side ([left], its least
 * width) no longer fits.
 */
fun planWidth(split: Dp, wanted: Dp, left: Dp): Dp = minOf(maxOf(wanted, MinPlan), maxOf(split - SplitDividerWidth - left, MinPlan))

/**
 * The divider between the left side and the plan: dragging it moves the
 * plan's edge ([onDrag] with each step), the release keeps it ([onRelease]),
 * a double tap goes back to the mode's own share ([onReset]).
 */
@Composable
private fun SplitDivider(onDrag: (Dp) -> Unit, onRelease: () -> Unit, onReset: () -> Unit) {
    val drag by rememberUpdatedState(onDrag)
    val release by rememberUpdatedState(onRelease)
    val reset by rememberUpdatedState(onReset)
    val shades = LocalShades.current
    Box(
        contentAlignment = Alignment.Center,
        modifier =
            Modifier.width(SplitDividerWidth)
                .fillMaxHeight()
                .background(shades.window)
                .pointerInput(Unit) { detectTapGestures(onDoubleTap = { reset() }) }
                .pointerInput(Unit) {
                    detectHorizontalDragGestures(onDragEnd = { release() }, onDragCancel = { release() }) { change, dx ->
                        change.consume()
                        drag(dx.toDp())
                    }
                }
                .testTag("split-divider"),
    ) {
        Box(Modifier.width(4.dp).height(40.dp).background(shades.muted, CircleShape))
    }
}
