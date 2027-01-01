//! Windows' own decoders for pictures, without a limit to their speed.
//!
//! They say up to which speed they give every picture: 3× for H.264, VP9 and AV1, 2× for MPEG-4
//! and WMV. Beyond that the player thins a film on this device, and shows one picture of many
//! seconds. At the next change of speed it stops for good, even at 1×. A film that comes from
//! [Kadro itself](crate::give) cannot be thinned. That goes on as fast as its decoder says it
//! can.
//!
//! But they can do more than they say, and give every picture at 4× as well. Where the machine
//! is too slow for that, the player leaves some out. Of a decoder that says nothing of speeds
//! Media Foundation takes it that any will do. So players get one that [does not](Tireless),
//! with Windows' own behind it for everything else.
//!
//! Like [the one for sounds](crate::sound) they are known to our own process only, and the
//! player finds them before the system's.

use std::{
    ffi::c_void,
    ptr,
    sync::{
        OnceLock,
        atomic::{AtomicU32, Ordering},
    },
};

use windows::{
    Win32::{
        Foundation::{CLASS_E_NOAGGREGATION, E_NOINTERFACE, S_OK},
        Media::MediaFoundation::{
            IMFActivate, IMFGetService, IMFGetService_Impl, IMFRateControl, IMFRateSupport, IMFTransform,
            IMFTransform_Vtbl, MF_E_TOPO_CODEC_NOT_FOUND, MF_E_UNSUPPORTED_SERVICE, MF_RATE_CONTROL_SERVICE,
            MFMediaType_Video, MFT_CATEGORY_VIDEO_DECODER, MFT_ENUM_FLAG_SYNCMFT, MFT_INPUT_STREAM_INFO,
            MFT_MESSAGE_TYPE, MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_STREAM_INFO, MFT_REGISTER_TYPE_INFO,
            MFTRegisterLocal,
        },
        System::Com::{IClassFactory, IClassFactory_Impl},
    },
    core::{
        BOOL, Error, GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, Ref, Result as Answer, implement, w,
    },
};

use crate::{formats, start};

/// Lets everything in this process that plays through Media Foundation show every picture at
/// any speed. To be called before the first film is opened.
pub fn register() -> Result<(), Error> {
    static REGISTERED: OnceLock<Result<(), Error>> = OnceLock::new();
    let registered = REGISTERED.get_or_init(|| {
        start()?;
        // Whoever finds one of ours takes it that there is a decoder.
        for format in formats::taken(MFT_CATEGORY_VIDEO_DECODER) {
            let pictures = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: format };
            // SAFETY: it copies what it is told, and keeps the factory.
            unsafe {
                MFTRegisterLocal(
                    &IClassFactory::from(Factory(format)),
                    &MFT_CATEGORY_VIDEO_DECODER,
                    w!("Windows' decoder, at any speed"),
                    MFT_ENUM_FLAG_SYNCMFT.0 as u32,
                    Some(&[pictures]),
                    None,
                )?;
            }
        }
        Ok(())
    });
    registered.clone()
}

/// Windows' own decoders for a format, the best one first.
fn theirs(format: GUID) -> Vec<IMFActivate> {
    formats::theirs(MFT_CATEGORY_VIDEO_DECODER, MFMediaType_Video, format)
}

/// Makes decoders for a format.
#[implement(IClassFactory)]
struct Factory(GUID);

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        wanted: *const GUID,
        object: *mut *mut c_void,
    ) -> Answer<()> {
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        // One may be there without the licence for it.
        // SAFETY: a plain call.
        let made = |one: &IMFActivate| unsafe { one.ActivateObject::<IMFTransform>() }.ok();
        let decoder = theirs(self.0).iter().find_map(made).ok_or(MF_E_TOPO_CODEC_NOT_FOUND)?;
        // SAFETY: both are the caller's, as `IClassFactory` has it.
        unsafe { Tireless::of(decoder).query(wanted, object).ok() }
    }

    fn LockServer(&self, _lock: BOOL) -> Answer<()> {
        Ok(())
    }
}

/// A decoder that says nothing of speeds, and leaves all else to one of Windows.
///
/// It is written out, as `implement` only makes objects that refuse what they were not made
/// for. Players ask Windows' decoders for more than is written down anywhere.
#[repr(C)]
struct Tireless {
    calls: &'static IMFTransform_Vtbl,
    owners: AtomicU32,
    theirs: IMFTransform,
}

impl Tireless {
    fn of(theirs: IMFTransform) -> IMFTransform {
        let made = Box::new(Tireless { calls: &CALLS, owners: AtomicU32::new(1), theirs });
        // SAFETY: it begins with a pointer to the calls of this interface, and has one owner.
        unsafe { IMFTransform::from_raw(Box::into_raw(made).cast()) }
    }
}

// SAFETY, for all of its calls: `this` is a `Tireless` that has an owner. Everything else is as
// the interfaces have it, and is handed on like that.

unsafe extern "system" fn query(this: *mut c_void, wanted: *const GUID, object: *mut *mut c_void) -> HRESULT {
    unsafe {
        let theirs = &(*this.cast::<Tireless>()).theirs;
        match *wanted {
            IUnknown::IID | IMFTransform::IID => {
                add_ref(this);
                object.write(this);
                S_OK
            }
            IMFRateSupport::IID | IMFRateControl::IID => {
                object.write(ptr::null_mut());
                E_NOINTERFACE
            }
            IMFGetService::IID => {
                let answer = theirs.query(wanted, object);
                if answer.is_ok() {
                    let services = Services(IMFGetService::from_raw(object.read()));
                    object.write(IMFGetService::from(services).into_raw());
                }
                answer
            }
            _ => theirs.query(wanted, object),
        }
    }
}

unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    unsafe { (*this.cast::<Tireless>()).owners.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    unsafe {
        let left = (*this.cast::<Tireless>()).owners.fetch_sub(1, Ordering::AcqRel) - 1;
        if left == 0 {
            drop(Box::from_raw(this.cast::<Tireless>()));
        }
        left
    }
}

/// Makes the table of the calls, with these handed on as they come.
macro_rules! handed_on {
    ($($call:ident($($name:ident: $kind:ty),+);)+) => {
        $(
            #[expect(non_snake_case, reason = "they are Media Foundation's names")]
            unsafe extern "system" fn $call(this: *mut c_void, $($name: $kind),+) -> HRESULT {
                unsafe {
                    let theirs = &(*this.cast::<Tireless>()).theirs;
                    (theirs.vtable().$call)(theirs.as_raw(), $($name),+)
                }
            }
        )+
        static CALLS: IMFTransform_Vtbl = IMFTransform_Vtbl {
            base__: IUnknown_Vtbl { QueryInterface: query, AddRef: add_ref, Release: release },
            $($call),+
        };
    };
}

handed_on! {
    GetStreamLimits(least_in: *mut u32, most_in: *mut u32, least_out: *mut u32, most_out: *mut u32);
    GetStreamCount(into: *mut u32, out: *mut u32);
    GetStreamIDs(count_in: u32, into: *mut u32, count_out: u32, out: *mut u32);
    GetInputStreamInfo(stream: u32, info: *mut MFT_INPUT_STREAM_INFO);
    GetOutputStreamInfo(stream: u32, info: *mut MFT_OUTPUT_STREAM_INFO);
    GetAttributes(attributes: *mut *mut c_void);
    GetInputStreamAttributes(stream: u32, attributes: *mut *mut c_void);
    GetOutputStreamAttributes(stream: u32, attributes: *mut *mut c_void);
    DeleteInputStream(stream: u32);
    AddInputStreams(count: u32, streams: *const u32);
    GetInputAvailableType(stream: u32, number: u32, kind: *mut *mut c_void);
    GetOutputAvailableType(stream: u32, number: u32, kind: *mut *mut c_void);
    SetInputType(stream: u32, kind: *mut c_void, flags: u32);
    SetOutputType(stream: u32, kind: *mut c_void, flags: u32);
    GetInputCurrentType(stream: u32, kind: *mut *mut c_void);
    GetOutputCurrentType(stream: u32, kind: *mut *mut c_void);
    GetInputStatus(stream: u32, flags: *mut u32);
    GetOutputStatus(flags: *mut u32);
    SetOutputBounds(from: i64, to: i64);
    ProcessEvent(stream: u32, event: *mut c_void);
    ProcessMessage(message: MFT_MESSAGE_TYPE, about: usize);
    ProcessInput(stream: u32, sample: *mut c_void, flags: u32);
    ProcessOutput(flags: u32, count: u32, samples: *mut MFT_OUTPUT_DATA_BUFFER, status: *mut u32);
}

/// Decoders are asked for what has to do with speeds in this way too.
#[implement(IMFGetService)]
struct Services(IMFGetService);

// SAFETY: what Media Foundation hands out may be used from any thread.
unsafe impl Send for Services {}
unsafe impl Sync for Services {}

impl IMFGetService_Impl for Services_Impl {
    fn GetService(&self, service: *const GUID, wanted: *const GUID, object: *mut *mut c_void) -> Answer<()> {
        // SAFETY: all of them are the caller's, as `IMFGetService` has it.
        unsafe {
            if *service == MF_RATE_CONTROL_SERVICE {
                object.write(ptr::null_mut());
                return Err(MF_E_UNSUPPORTED_SERVICE.into());
            }
            (self.0.vtable().GetService)(self.0.as_raw(), service, wanted, object).ok()
        }
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Media::MediaFoundation::{
        ICodecAPI, IMFQualityAdvise, MFGetService, MFRATE_FORWARD, MFT_ENUM_FLAG_LOCALMFT,
        MFT_PROCESS_LOCAL_Attribute, MFVideoFormat_H264, MFVideoFormat_HEVC, MFVideoFormat_MP4V,
        MFVideoFormat_Theora,
    };

    use super::*;

    fn ours(format: GUID) -> Vec<IMFActivate> {
        let wanted = Some((MFMediaType_Video, format));
        let mut all = formats::decoders(MFT_CATEGORY_VIDEO_DECODER, wanted, MFT_ENUM_FLAG_LOCALMFT);
        // It lists the system's behind them.
        all.retain(|one| unsafe { one.GetUINT32(&MFT_PROCESS_LOCAL_Attribute).is_ok() });
        all
    }

    fn first(all: &[IMFActivate]) -> IMFTransform {
        unsafe { all[0].ActivateObject().unwrap() }
    }

    /// What the fastest speed is at which a decoder gives every picture, if it says so.
    fn limit(decoder: &IMFTransform) -> Option<f32> {
        let mut found = ptr::null_mut();
        let service = &MF_RATE_CONTROL_SERVICE;
        unsafe {
            MFGetService(decoder, service, &IMFRateSupport::IID, &mut found).ok()?;
            IMFRateSupport::from_raw(found).GetFastestRate(MFRATE_FORWARD, false).ok()
        }
    }

    #[test]
    fn decoders_say_nothing_of_speeds() {
        register().unwrap();
        let (theirs, ours) = (first(&theirs(MFVideoFormat_H264)), first(&ours(MFVideoFormat_H264)));
        // Kadro goes up to 4×. Once Windows does as well there is no need for any of this.
        assert!(limit(&theirs).is_some_and(|limit| limit < 4.0));
        assert_eq!(limit(&ours), None);
        assert!(theirs.cast::<IMFRateSupport>().is_ok() && ours.cast::<IMFRateSupport>().is_err());
        assert!(ours.cast::<IMFRateControl>().is_err());
        // For everything else there is the one behind it.
        assert!(ours.cast::<ICodecAPI>().is_ok() && ours.cast::<IMFQualityAdvise>().is_ok());
        let about = |decoder: &IMFTransform| unsafe { decoder.GetAttributes().unwrap().GetCount().unwrap() };
        assert!(about(&theirs) > 0);
        assert_eq!(about(&ours), about(&theirs));
    }

    #[test]
    fn a_decoder_goes_with_its_last_owner() {
        register().unwrap();
        let decoder = first(&ours(MFVideoFormat_H264));
        assert_eq!(decoder.cast::<IUnknown>().unwrap(), decoder.cast::<IMFTransform>().unwrap().into());
        let decoder = Tireless::of(decoder);
        let other = decoder.clone();
        drop(decoder);
        unsafe { assert_eq!((other.vtable().base__.Release)(other.into_raw()), 0) };
    }

    #[test]
    fn there_is_one_where_windows_has_one() {
        register().unwrap();
        for format in [MFVideoFormat_H264, MFVideoFormat_MP4V, MFVideoFormat_HEVC, MFVideoFormat_Theora] {
            let name = formats::name_of(format);
            assert_eq!(ours(format).is_empty(), theirs(format).is_empty(), "{name}");
        }
    }
}
