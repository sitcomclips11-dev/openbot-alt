package com.openbotalt.data

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** Wire protocol — must match crates/ob-core/src/protocol.rs field-for-field. */

@Serializable
data class Agent(
    val id: String = "",
    val name: String = "",
    val instructions: String = "",
    val harness: String = "opencode",
    val model: String = "",
    @SerialName("reasoning_effort") val reasoningEffort: String = "medium",
    val workspace: String = "",
    @SerialName("avatar_seed") val avatarSeed: String = "",
    @SerialName("avatar_hue") val avatarHue: Int? = null,
    @SerialName("avatar_color") val avatarColor: String? = null,
    @SerialName("avatar_shape") val avatarShape: String = "cercle",
    @SerialName("avatar_expression") val avatarExpression: String = "neutre",
    @SerialName("created_at") val createdAt: Long = 0,
    val archived: Boolean = false,
)

@Serializable
data class ChatMessage(
    val id: String = "",
    @SerialName("agent_id") val agentId: String = "",
    val role: String = "",
    val text: String = "",
    val ts: Long = 0,
    val status: String = "",
)

@Serializable
data class HarnessInfo(
    val id: String = "",
    val name: String = "",
    val kind: String = "",
    val installed: Boolean = false,
    val source: String = "",
    @SerialName("binary_path") val binaryPath: String? = null,
    val version: String? = null,
    @SerialName("managed_version") val managedVersion: String? = null,
    @SerialName("latest_version") val latestVersion: String? = null,
    @SerialName("update_available") val updateAvailable: Boolean = false,
    val installable: Boolean = false,
    @SerialName("sign_in_hint") val signInHint: String = "",
)

@Serializable
data class ModelInfo(
    @SerialName("harness_id") val harnessId: String = "",
    val id: String = "",
    val name: String = "",
    val provider: String? = null,
    @SerialName("is_free") val isFree: Boolean = false,
    val source: String = "",
    @SerialName("fetched_at") val fetchedAt: Long = 0,
)

@Serializable
data class PairStartResponse(
    val code: String = "",
    @SerialName("server_url") val serverUrl: String = "",
    @SerialName("expires_at") val expiresAt: Long = 0,
    @SerialName("qr_payload") val qrPayload: String = "",
)

@Serializable
data class PairRequest(val code: String = "", @SerialName("device_name") val deviceName: String? = null)

@Serializable
data class PairResponse(
    val token: String = "",
    @SerialName("server_url") val serverUrl: String = "",
    @SerialName("protocol_version") val protocolVersion: Int = 1,
)

@Serializable
data class SendMessageRequest(val text: String = "", @SerialName("agent_id") val agentId: String? = null, val model: String? = null)

@Serializable
data class TunnelStatus(
    @SerialName("cloudflare_installed") val cloudflareInstalled: Boolean = false,
    @SerialName("cloudflare_public_url") val cloudflarePublicUrl: String? = null,
    @SerialName("cloudflare_running") val cloudflareRunning: Boolean = false,
    @SerialName("tailscale_installed") val tailscaleInstalled: Boolean = false,
    @SerialName("tailscale_magicdns") val tailscaleMagicdns: String? = null,
    @SerialName("tailscale_ip") val tailscaleIp: String? = null,
    @SerialName("tailscale_url") val tailscaleUrl: String? = null,
)

@Serializable
data class NotchPresentation(
    val mode: String = "idle",
    @SerialName("agent_id") val agentId: String? = null,
    val title: String = "",
    val subtitle: String = "",
    val priority: Int = 0,
)
