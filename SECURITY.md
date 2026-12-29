# Security

Please report a vulnerability privately: on this repository open **Security**, then **Report a vulnerability**. Say what you found, how to repeat it and which version you used.
Only the latest release gets fixes.

Download Kairos only from [the releases page](https://github.com/LORDSL360/Kairos-rust/releases). GitHub shows the SHA-256 of each file there; compare it with `Get-FileHash .\Kairos-Setup.exe`.
Updates come from the same page over HTTPS and are checked against that SHA-256, which catches a damaged download but does not prove who published it.
The captions engine and models are downloaded only after you agree, and their SHA-256 is checked before use.
