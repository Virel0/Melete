### Changed

- Melete reserves folder names formed by `melete-watch-` and 32 hex
  digits for streaming. Ordinary grabs, imports and leftover cleanup
  skip these folders even when previews are off.
- An automatic grab whose best release is being streamed takes the next
  best release instead of stopping.
