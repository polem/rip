package local.rip

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.hardware.usb.UsbManager
import uniffi.rip_ffi.setTraktorPhono

/** A Traktor Audio 6 over USB, whose phono preamps Android's audio has no control for: the app sets them itself. */
object Traktor {
    private const val VENDOR = 0x17cc
    /** In its class-compliant mode. */
    private const val AUDIO_6 = 0x1011

    private fun plugged(usb: UsbManager) = usb.deviceList.values.firstOrNull { it.vendorId == VENDOR && it.productId == AUDIO_6 }

    /** Ahead of recording: the user's answer is read when it starts. */
    fun askPermission(context: Context) {
        val usb = context.getSystemService(UsbManager::class.java)
        val device = plugged(usb)?.takeUnless(usb::hasPermission) ?: return
        val intent = Intent("local.rip.USB_PERMISSION").setPackage(context.packageName)
        usb.requestPermission(device, PendingIntent.getBroadcast(context, 0, intent, PendingIntent.FLAG_MUTABLE))
    }

    /** Sets its input pair `pair` to phono when the app may use it. Blocks on a control transfer. */
    fun setPhono(context: Context, pair: Int) {
        val usb = context.getSystemService(UsbManager::class.java)
        val device = plugged(usb)?.takeIf(usb::hasPermission) ?: return
        val connection = usb.openDevice(device) ?: return
        try {
            setTraktorPhono(connection.fileDescriptor, pair.toUShort())
        } finally {
            connection.close()
        }
    }
}
