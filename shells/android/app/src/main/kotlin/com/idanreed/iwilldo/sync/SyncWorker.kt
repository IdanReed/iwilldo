package com.idanreed.iwilldo.sync

import android.content.Context
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import com.idanreed.iwilldo.IWillDoApp
import com.idanreed.iwilldo.shared.AppEvent
import com.idanreed.iwilldo.shared.Event
import com.idanreed.iwilldo.shared.Phase
import com.idanreed.iwilldo.shared.SyncState
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Background sync (docs/core.md, "Sync"): every 15 minutes while online,
 * WorkManager wakes the process and sends `AppEvent.BackgroundSync`. The core
 * decides whether a round runs (signed in, none in flight; an event before
 * the replica has loaded waits for it); this worker only keeps the process
 * alive until the round settles. A widget toggle queues a one-off run too.
 */
class SyncWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val core = (applicationContext as IWillDoApp).core
        core.update(Event.App(AppEvent.BackgroundSync))
        val loaded = withTimeoutOrNull(20_000) { core.view.first { it.phase != Phase.LOADING } } ?: return Result.retry()
        if (loaded.sync.state == SyncState.SIGNEDOUT) return Result.success()
        // The round shows as Syncing with the next render; then wait for it to end.
        withTimeoutOrNull(3_000) { core.view.first { it.sync.state == SyncState.SYNCING } }
        withTimeoutOrNull(120_000) { core.view.first { it.sync.state != SyncState.SYNCING } }
        return Result.success()
    }

    companion object {
        private const val PERIODIC = "iwilldo-sync"
        private const val SOON = "iwilldo-sync-soon"

        private val online = Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build()

        fun schedule(context: Context) {
            val request = PeriodicWorkRequestBuilder<SyncWorker>(15, TimeUnit.MINUTES).setConstraints(online).build()
            WorkManager.getInstance(context).enqueueUniquePeriodicWork(PERIODIC, ExistingPeriodicWorkPolicy.KEEP, request)
        }

        /** A one-off round once online (after a change made with no activity open). */
        fun syncSoon(context: Context) {
            val request = OneTimeWorkRequestBuilder<SyncWorker>().setConstraints(online).build()
            WorkManager.getInstance(context).enqueueUniqueWork(SOON, ExistingWorkPolicy.REPLACE, request)
        }
    }
}
