//! Mac の Vision（端末内で処理する）。

use objc2::AnyThread;
use objc2::rc::{Retained, autoreleasepool};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSString};
use objc2_vision::{
    VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel,
};

use crate::{Error, Line};

pub(crate) fn recognize(image: &[u8], tags: &[&str]) -> Result<Vec<Line>, Error> {
    // 呼ぶ側のスレッドに自動解放の入れ物があるとは限らない
    autoreleasepool(|_| {
        let request = VNRecognizeTextRequest::new();
        request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        let languages: Vec<_> = tags.iter().map(|t| NSString::from_str(t)).collect();
        request.setRecognitionLanguages(&NSArray::from_retained_slice(&languages));
        request.setUsesLanguageCorrection(true);

        let handler = VNImageRequestHandler::initWithData_options(
            VNImageRequestHandler::alloc(),
            &NSData::with_bytes(image),
            &NSDictionary::new(),
        );
        let requests: [Retained<VNRequest>; 1] = [request.clone().into_super().into_super()];
        // NSError の中身は出さない（資料の内容が混ざらないように）
        handler
            .performRequests_error(&NSArray::from_retained_slice(&requests))
            .map_err(|_| Error::Failed)?;

        let Some(observations) = request.results() else {
            return Ok(Vec::new());
        };
        Ok(observations
            .iter()
            .filter_map(|observation| {
                let text = observation
                    .topCandidates(1)
                    .firstObject()?
                    .string()
                    .to_string();
                // SAFETY: 引数の無い読み出しで、observation は生きている
                let rect = unsafe { observation.boundingBox() };
                Some(Line {
                    text,
                    x: rect.origin.x,
                    y: rect.origin.y,
                    width: rect.size.width,
                    height: rect.size.height,
                })
            })
            .collect())
    })
}
