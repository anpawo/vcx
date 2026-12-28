import CoreAudio
import IOKit

/// A device of the Mac that hears.
struct InputDevice {
    let id: AudioDeviceID

    /// The default input, except a Bluetooth one while the Mac's own microphone can hear: headphones take about a second
    /// to open theirs, and the first word is lost.
    static func toDictate() -> InputDevice? {
        let system = AudioObjectID(kAudioObjectSystemObject)
        guard let chosen = values(kAudioHardwarePropertyDefaultInputDevice, of: system, as: AudioDeviceID.self).first, chosen != kAudioObjectUnknown else { return nil }
        let device = InputDevice(id: chosen)
        guard device.isBluetooth, !lidIsClosed else { return device }
        let all = values(kAudioHardwarePropertyDevices, of: system, as: AudioDeviceID.self).map(InputDevice.init)
        return all.first { $0.transport == kAudioDeviceTransportTypeBuiltIn && $0.format != nil } ?? device
    }

    /// What it hands over, or nil when it does not hear.
    var format: AudioStreamBasicDescription? {
        Self.values(kAudioDevicePropertyStreamFormat, of: id, as: AudioStreamBasicDescription.self).first
    }

    private var transport: UInt32? { Self.values(kAudioDevicePropertyTransportType, of: id, as: UInt32.self).first }

    private var isBluetooth: Bool { [kAudioDeviceTransportTypeBluetooth, kAudioDeviceTransportTypeBluetoothLE].contains(transport) }

    /// The Mac's own microphone is cut off under a closed lid.
    private static var lidIsClosed: Bool {
        let power = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("IOPMrootDomain"))
        defer { IOObjectRelease(power) }
        return IORegistryEntryCreateCFProperty(power, "AppleClamshellState" as CFString, nil, 0)?.takeRetainedValue() as? Bool ?? false
    }

    private static func values<Value: BitwiseCopyable>(_ selector: AudioObjectPropertySelector, of object: AudioObjectID, as _: Value.Type) -> [Value] {
        let scope = object == AudioObjectID(kAudioObjectSystemObject) ? kAudioObjectPropertyScopeGlobal : kAudioObjectPropertyScopeInput
        var address = AudioObjectPropertyAddress(mSelector: selector, mScope: scope, mElement: kAudioObjectPropertyElementMain), size: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(object, &address, 0, nil, &size) == noErr, size > 0 else { return [] }
        return [Value](unsafeUninitializedCapacity: Int(size) / MemoryLayout<Value>.stride) { buffer, count in
            let read = AudioObjectGetPropertyData(object, &address, 0, nil, &size, buffer.baseAddress!)
            count = read == noErr ? Int(size) / MemoryLayout<Value>.stride : 0
        }
    }
}
