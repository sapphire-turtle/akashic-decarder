return {
  target = "all_enemies",
  on_play = function(ctx, self, target)
    for _, u in ipairs(ctx:enemies(self)) do
      ctx:damage(u, 3)
    end
  end,
}
