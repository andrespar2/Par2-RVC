# Lista las voces SAPI instaladas en Windows en formato JSON.
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Speech
$synth = New-Object System.Speech.Synthesis.SpeechSynthesizer
try {
    $voices = @()
    foreach ($v in $synth.GetInstalledVoices()) {
        if ($v.Enabled) {
            $info = $v.VoiceInfo
            $voices += [pscustomobject]@{
                name = $info.Name
                culture = $info.Culture.Name
                language = $info.Culture.TwoLetterISOLanguageName
                gender = $info.Gender.ToString()
                age = $info.Age.ToString()
                engine = "sapi"
            }
        }
    }
    $voices | ConvertTo-Json -Depth 4 -Compress
} finally {
    $synth.Dispose()
}
