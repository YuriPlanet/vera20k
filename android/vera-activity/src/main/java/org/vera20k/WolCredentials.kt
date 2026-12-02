package org.vera20k

import android.app.Activity
import android.os.CancellationSignal
import androidx.core.content.ContextCompat
import androidx.credentials.CreateCredentialResponse
import androidx.credentials.CreatePasswordRequest
import androidx.credentials.CredentialManager
import androidx.credentials.CredentialManagerCallback
import androidx.credentials.GetCredentialRequest
import androidx.credentials.GetCredentialResponse
import androidx.credentials.GetPasswordOption
import androidx.credentials.PasswordCredential
import androidx.credentials.exceptions.CreateCredentialException
import androidx.credentials.exceptions.GetCredentialException

/**
 * The system password provider for the WOL sign-in form.
 *
 * Credential Manager needs only an Activity, not a View, so it works beside the
 * game's own Edit nodes. The engine asks for a credential when the account form
 * opens and saves a typed/registered password only after a successful sign-in.
 */
class WolCredentials(
    private val activity: Activity,
    private val onResult: (String?, String?, String?) -> Unit,
) {
    private val manager: CredentialManager? = try {
        CredentialManager.create(activity)
    } catch (error: Throwable) {
        android.util.Log.w("Vera20k", "credential manager unavailable: $error")
        null
    }

    private var pendingGet: CancellationSignal? = null

    fun request() {
        if (activity.isFinishing || activity.isDestroyed) return
        val credentialManager = manager ?: run {
            onResult(null, null, "credential manager unavailable")
            return
        }
        if (pendingGet != null) return
        val signal = CancellationSignal()
        pendingGet = signal
        val request = GetCredentialRequest.Builder()
            .addCredentialOption(GetPasswordOption())
            .build()
        try {
            credentialManager.getCredentialAsync(
                activity,
                request,
                signal,
                ContextCompat.getMainExecutor(activity),
                object : CredentialManagerCallback<GetCredentialResponse, GetCredentialException> {
                    override fun onResult(result: GetCredentialResponse) {
                        if (pendingGet === signal) pendingGet = null
                        val password = result.credential as? PasswordCredential
                        if (password == null) {
                            onResult(null, null, "unsupported credential")
                            return
                        }
                        onResult(password.id, password.password, null)
                    }

                    override fun onError(error: GetCredentialException) {
                        if (pendingGet === signal) pendingGet = null
                        onResult(null, null, error.message ?: error.type)
                    }
                },
            )
        } catch (error: Throwable) {
            if (pendingGet === signal) pendingGet = null
            android.util.Log.w("Vera20k", "credential request failed: $error")
            onResult(null, null, error.message ?: error.javaClass.simpleName)
        }
    }

    fun cancelRequest() {
        val signal = pendingGet ?: return
        pendingGet = null
        try {
            signal.cancel()
        } catch (_: Throwable) {
        }
    }

    fun save(name: String, password: String) {
        if (name.isEmpty() || password.isEmpty()) return
        if (activity.isFinishing || activity.isDestroyed) return
        val credentialManager = manager ?: return
        try {
            credentialManager.createCredentialAsync(
                activity,
                CreatePasswordRequest(name, password),
                null,
                ContextCompat.getMainExecutor(activity),
                object : CredentialManagerCallback<CreateCredentialResponse, CreateCredentialException> {
                    override fun onResult(result: CreateCredentialResponse) {}

                    override fun onError(error: CreateCredentialException) {
                        android.util.Log.w("Vera20k", "credential save refused: ${error.type}")
                    }
                },
            )
        } catch (error: Throwable) {
            android.util.Log.w("Vera20k", "credential save failed: $error")
        }
    }
}
