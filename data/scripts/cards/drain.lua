return {
  target = "enemy_unit",
  on_play = function(ctx, self, target)
    ctx:damage(target, 3)
    ctx:heal(ctx:player(), 2)
  end,
}
