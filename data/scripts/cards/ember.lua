return {
  target = "enemy_unit",
  on_play = function(ctx, self, target)
    ctx:damage(target, 4)
  end,
}
