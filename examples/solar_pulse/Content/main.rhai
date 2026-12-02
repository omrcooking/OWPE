// Runs inside OWPE Secure Addon Virtual Machine (OSAVM)
// Zero file/network/process access; bounded execution budget.
fn on_frame(t, dt, speed, density, custom) {
    let sec = owpe_second();
    let pulse = 0.5 + 0.5 * (t * 1.4).sin();
    let ring_shift = (sec / 60.0) * 6.28318;
    owpe_uniform(0, pulse * custom);
    owpe_uniform(1, ring_shift);
    owpe_uniform(2, density);
}
