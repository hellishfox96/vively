use std::{
    io::Read,
    process::{Child, Command, Stdio},
    sync::mpsc,
};

pub fn devices() -> Vec<(u32, String)> {
    let mut result = vec![(u32::MAX, "По умолчанию".into())];
    if let Ok(out) = Command::new("pactl")
        .args(["list", "short", "sources"])
        .output()
    {
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let mut fields = line.split_whitespace();
            if let (Some(id), Some(name)) =
                (fields.next().and_then(|v| v.parse().ok()), fields.next())
            {
                if !name.ends_with(".monitor") {
                    result.push((id, name.into()));
                }
            }
        }
    }
    result
}
pub struct Mic {
    child: Child,
    data: mpsc::Receiver<[i16; 960]>,
}
impl Mic {
    pub fn open(name: &str) -> Result<Self, String> {
        let mut cmd = Command::new("parec");
        cmd.args([
            "--raw",
            "--format=s16le",
            "--channels=1",
            "--rate=48000",
            "--latency-msec=20",
        ]);
        if !name.is_empty() {
            cmd.arg(format!("--device={name}"));
        }
        let mut child = cmd
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("parec: {e}"))?;
        let mut stdout = child.stdout.take().unwrap();
        let (tx, data) = mpsc::sync_channel(6);
        std::thread::spawn(move || {
            let mut bytes = [0u8; 1920];
            while stdout.read_exact(&mut bytes).is_ok() {
                let pcm =
                    std::array::from_fn(|i| i16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]]));
                if matches!(tx.try_send(pcm), Err(mpsc::TrySendError::Disconnected(_))) {
                    break;
                }
            }
        });
        Ok(Self { child, data })
    }
    pub fn read(&mut self, mut observe: impl FnMut(&[i16], f32)) -> Result<Option<f32>, String> {
        if self.child.try_wait().map_err(|e| e.to_string())?.is_some() {
            return Err("Проверьте источник звука PulseAudio".into());
        }
        let mut peak = None;
        for pcm in self.data.try_iter().take(6) {
            let rms = (pcm.iter().map(|&x| (x as f32).powi(2)).sum::<f32>() / 960.).sqrt() / 32768.;
            observe(&pcm, rms);
            peak = Some(rms.max(peak.unwrap_or(0.)));
        }
        Ok(peak)
    }
}
impl Drop for Mic {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
