package dev.dkk115.coy.telling

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.os.Build
import dev.dkk115.coy.CoyApp
import dev.dkk115.coy.model.Net
import dev.dkk115.coy.store.Passing
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.time.Duration.Companion.seconds

/**
 * Has the phone wake the app once there is Wi-Fi, for a file of which the person said that it can wait for that. Until then nothing has to be
 * held, and the app may be ended.
 *
 * From Android 14 on the phone has a kind of job for what a person started, without the ten minutes that others get. It has to be planned while
 * the person sees the app or has just pressed a button of it; where the phone does not take it as one, it is planned as an ordinary one, and goes
 * on in the next one after ten minutes.
 */
class WifiJob : JobService() {
    private val app get() = application as CoyApp
    private var work: Job? = null

    override fun onStartJob(params: JobParameters): Boolean {
        val named = Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE && params.isUserInitiatedJob
        if (named) {
            setNotification(params, Notifications.STAYING, app.stayingNotification(), JOB_END_NOTIFICATION_POLICY_REMOVE)
        }
        work =
            app.scope.launch {
                // The phone took one notification for this. How far the file is by now it does not know.
                val telling = if (named) launch { app.tellWhatGoes() } else null
                app.computers.started()
                // The computer may be asleep, and there is no telling for how long.
                withTimeoutOrNull(PATIENCE) { app.porter.passing.first { it.net == Net.Free && it.moving.isNotEmpty() } }
                app.porter.passing.first { it.net != Net.Free || it.moving.isEmpty() }
                // Written once more after the end it would stay there for good.
                telling?.cancel()
                jobFinished(params, app.porter.passing.value.wantsWifi)
            }
        return true
    }

    override fun onStopJob(params: JobParameters): Boolean {
        work?.cancel()
        // What has come is written down, and the next one goes on from there.
        return app.porter.passing.value.wantsWifi
    }

    companion object {
        private const val ID = 1
        private val PATIENCE = 60.seconds

        /** [wanted]: some file goes over Wi-Fi alone ([Passing.wantsWifi]). */
        fun plan(context: Context, wanted: Boolean) {
            val jobs = context.getSystemService(JobScheduler::class.java)
            val planned = jobs.getPendingJob(ID) != null
            if (!wanted && planned) jobs.cancel(ID)
            if (!wanted || planned) return
            fun job(ofThePerson: Boolean) = JobInfo
                .Builder(ID, ComponentName(context, WifiJob::class.java))
                .setRequiredNetworkType(JobInfo.NETWORK_TYPE_UNMETERED)
                .setPersisted(true)
                .apply { if (ofThePerson && Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) setUserInitiated(true) }
                .build()
            val taken = Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE && jobs.schedule(job(ofThePerson = true)) == JobScheduler.RESULT_SUCCESS
            if (!taken) jobs.schedule(job(ofThePerson = false))
        }
    }
}
