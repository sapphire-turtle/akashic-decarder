return {
  target = "none",
  on_play = function(ctx, self, target)
    ctx:heal(ctx:player(), 6)
  end,
}
