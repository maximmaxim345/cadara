sample-close = Klup
sample-delete = { $count ->
    [one] Dok { $count } ta { $project } vom?
    [few] Doki { $count } ta { $project } vom?
    [many] Dokov { $count } ta { $project } vom?
   *[other] Doka { $count } ta { $project } vom?
}
sample-names-a-button = Dali pa [{ sample-close }].
sample-click = Klik
    .touch = Tap
sample-tool = Rund.
    .title = Rundo
sample-wrong-gap = { $part } nix.
sample-chooses-by-name = { $name ->
    [one] A
   *[other] B
}
sample-leaves-out = Dut.
sample-no-touch = Klik to
sample-broken = { $count ->
sample-function = { DATETIME($day) }
sample-unknown = Nada
