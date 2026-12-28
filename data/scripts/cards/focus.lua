return {
  target = "none",
  on_play = function(ctx, self, target)
    ctx:gain_energy(1)
    ctx:draw(1)
  end,
}
