-- Run by the script runner that ships with DaVinci Resolve, for src/resolve.rs.
-- arg[1] is what to do, "check" or "export". arg[2] is the job folder. It holds job.txt: the
-- project's name, the job folder's full path, then the full path of each photo, one per line.
-- The answer goes to result.txt there: a word on the first line, details on the next ones.

local action, dir = arg[1], arg[2]
local windows = package.config:sub(1, 1) == "\\"

local function answer(...)
  local out = assert(io.open(dir .. "/result.txt", "wb"))
  out:write(table.concat({ ... }, "\n"), "\n")
  out:close()
end

-- Resolve adds a hidden "__flags" entry to its lists, so only the numbered entries count.
local function entries(list)
  local found = {}
  for key, value in pairs(list or {}) do
    if type(key) == "number" then found[#found + 1] = value end
  end
  return found
end

-- Runs `try` up to three times, for calls that fail while Resolve is still loading.
local function attempt(try)
  for turn = 1, 3 do
    local result = try()
    if result then return result end
    if turn < 3 and bmd.wait then bmd.wait(2) end
  end
end

local function first_drx()
  local command = windows and 'dir /b "' .. dir .. '\\grade*.drx" 2>nul'
    or "ls '" .. dir:gsub("'", "'\\''") .. "' | grep '^grade.*\\.drx$'"
  local pipe = io.popen(command)
  local name = pipe:read("*l")
  pipe:close()
  name = name and name:gsub("[\r\n]", "")
  return name ~= "" and name or nil
end

-- The grade to apply, as a .drx file, since scripts cannot apply a PowerGrade itself. It is the
-- first one in the PowerGrade album called Gallra, or else the user's own fallback.drx.
-- Resolve is reported to export a PowerGrade only while the Gallery is showing.
local function find_grade(project, full)
  local gallery, wanted = project:GetGallery(), false
  for _, album in ipairs(entries(gallery:GetGalleryPowerGradeAlbums())) do
    local still = tostring(gallery:GetAlbumName(album)):lower() == "gallra" and entries(album:GetStills())[1]
    if still then
      wanted = true
      attempt(function() return album:ExportStills({ still }, full, "grade", "drx") end)
      local name = first_drx()
      if name then return full .. (windows and "\\" or "/") .. name end
      break
    end
  end
  local own = io.open(dir .. "/fallback.drx", "rb")
  if own then
    own:close()
    return full .. (windows and "\\" or "/") .. "fallback.drx"
  end
  return nil, wanted
end

local function apply_grade(project, photos, full)
  local grade, wanted = find_grade(project, full)
  if not grade then
    return wanted and "Resolve did not give out the grade in the Gallra album. "
      .. "Show the Gallery on the Color page next time." or nil
  end
  local done = 0
  for _, photo in ipairs(photos) do
    if not attempt(function() return photo:GetNodeGraph():ApplyGradeFromDRX(grade, 0) end) then break end
    done = done + 1
  end
  if done < #photos then
    return string.format("The grade went on %d of %d photos only.", done, #photos)
  end
end

-- What is in the open project, or nil. A new project closes it, so it must hold nothing.
local function open_work(manager)
  local open = manager:GetCurrentProject()
  if not open then return nil end
  local root = open:GetMediaPool():GetRootFolder()
  if #entries(root:GetClipList()) > 0 or #entries(root:GetSubFolderList()) > 0 or open:GetTimelineCount() > 0 then
    return open:GetName()
  end
end

local function unique_name(manager, wanted)
  local taken = {}
  for _, name in ipairs(entries(manager:GetProjectListInCurrentFolder())) do taken[name:lower()] = true end
  local name, n = wanted, 1
  while taken[name:lower()] do
    n = n + 1
    name = wanted .. " (" .. n .. ")"
  end
  return name
end

local function export(resolve, manager)
  local lines = {}
  for line in io.lines(dir .. "/job.txt") do lines[#lines + 1] = line end
  local name, full = unique_name(manager, table.remove(lines, 1)), table.remove(lines, 1)

  local project = attempt(function() return manager:CreateProject(name) end)
  if not project then return "failed", "Resolve did not create the project." end
  -- Never import into a project that was there before.
  local current = manager:GetCurrentProject()
  if not current or current:GetName() ~= name then
    return "failed", "Resolve did not open the new project, so nothing was imported."
  end

  local pool, items, notes = project:GetMediaPool(), {}, {}
  -- One file per call: together, numbered files would become one image sequence.
  for _, path in ipairs(lines) do
    for _, item in ipairs(entries(pool:ImportMedia({ path }))) do items[#items + 1] = item end
  end
  if #items == 0 then return "failed", "Resolve imported none of the photos." end
  if #items ~= #lines then
    notes[#notes + 1] = string.format("Resolve imported %d of %d photos.", #items, #lines)
  end

  -- A step that fails is noted, and never undoes the ones before it.
  local function step(what, run)
    local ok, result = pcall(run)
    if not ok then notes[#notes + 1] = what end
    return ok and result or nil
  end

  -- AddToPhotoAlbum is reported to add nothing, so the album is made from the photos.
  local album = step("Resolve could not make a photo album. That needs version 21.1.2 or newer.", function()
    return assert(pool:CreatePhotoAlbumFromPhotos(name, items))
  end)
  if album then
    step("The Color page did not open with the album.", function()
      assert(attempt(function()
        resolve:OpenPage("color")
        project:SetCurrentPhotoAlbum(album)
        local shown = project:GetCurrentPhotoAlbum()
        return resolve:GetCurrentPage() == "color" and shown and shown:GetUniqueId() == album:GetUniqueId()
      end))
    end)
    notes[#notes + 1] = step("The grade could not be applied.", function()
      return apply_grade(project, entries(album:GetPhotoList()), full)
    end)
  end
  if not manager:SaveProject() then notes[#notes + 1] = "Resolve did not save the project." end
  return "done", name, unpack(notes)
end

local function run()
  local resolve = bmd and bmd.scriptapp and bmd.scriptapp("Resolve")
  local manager = resolve and resolve:GetProjectManager()
  if not manager then return "closed" end
  local work = open_work(manager)
  if work then return "busy", work end
  if action == "check" then return "ready" end
  return export(resolve, manager)
end

local result = { pcall(run) }
if result[1] then
  answer(unpack(result, 2))
else
  answer("failed", tostring(result[2]))
end
