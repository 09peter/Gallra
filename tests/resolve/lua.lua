-- A stand-in for DaVinci Resolve, with only the calls that src/resolve.lua makes. The file
-- `scenario` in FAKE_RESOLVE names what goes wrong, and `calls` lists what was asked.
local home = os.getenv("FAKE_RESOLVE")

local function read(name)
  local file = io.open(home .. "/" .. name)
  local text = file and file:read("*a")
  if file then file:close() end
  return text
end

local scenario = read("scenario") or ""
local function is(what) return scenario:find(what, 1, true) ~= nil end

local function call(...)
  local out = io.open(home .. "/calls", "a")
  out:write(table.concat({ ... }, " "), "\n")
  out:close()
end

-- Resolve puts this entry in its lists.
local function list(items)
  items.__flags = 1048832
  return items
end

local page, open_album, clips = "edit", nil, {}

local function photo(path)
  return {
    GetNodeGraph = function()
      return {
        ApplyGradeFromDRX = function(_, drx, mode)
          local file = assert(io.open(drx))
          call("grade", path:match("[^/]+$"), file:read("*a"), mode)
          file:close()
          return page == "color" and not is("no grading")
        end,
      }
    end,
  }
end

local pool = {
  GetRootFolder = function()
    return {
      GetClipList = function() return list(is("open work") and { {} } or {}) end,
      GetSubFolderList = function() return list({}) end,
    }
  end,
  ImportMedia = function(_, paths)
    call("import", unpack(paths))
    assert(io.open(paths[1])):close()
    if is("refuses all") or is("refuses one") and #clips == 0 and not paths[1]:find("0002") then return nil end
    clips[#clips + 1] = paths[1]
    return list({ paths[1] })
  end,
  CreatePhotoAlbumFromPhotos = not is("old version") and function(_, name, items)
    call("album", name, #items)
    local photos = {}
    for i, path in ipairs(items) do photos[i] = photo(path) end
    return {
      GetUniqueId = function() return "album" end,
      GetPhotoList = function() return list(photos) end,
    }
  end or nil,
}

local gallery = {
  GetGalleryPowerGradeAlbums = function()
    return list({
      { name = "PowerGrade 1", GetStills = function() return list({}) end },
      {
        name = is("no album") and "Films" or "Gallra",
        GetStills = function() return list({ "first", "second" }) end,
        ExportStills = function(_, stills, folder, prefix, format)
          if is("no export") then return false end
          local out = assert(io.open(folder .. "/" .. prefix .. "_1.1.1." .. format, "w"))
          out:write("the " .. stills[1] .. " grade")
          out:close()
          return true
        end,
      },
    })
  end,
  GetAlbumName = function(_, album) return album.name end,
}

local function project(name)
  return {
    GetName = function() return name end,
    GetMediaPool = function() return pool end,
    GetTimelineCount = function() return 0 end,
    GetGallery = function() return gallery end,
    SetCurrentPhotoAlbum = function(_, album) open_album = album end,
    GetCurrentPhotoAlbum = function() return open_album end,
  }
end

local current = project("Wedding")

local manager = {
  GetCurrentProject = function() return current end,
  GetProjectListInCurrentFolder = function() return list({ "Wedding", "Photos" }) end,
  CreateProject = function(_, name)
    call("project", name)
    current = project(name)
    return current
  end,
  SaveProject = function()
    -- Holds the export until the test has seen what it wants of it.
    while is("held") and not read("go") do os.execute("sleep 0.05") end
    call("save")
    return true
  end,
}

local resolve = {
  GetProjectManager = function() return manager end,
  OpenPage = function(_, name)
    call("page", name)
    page = name
  end,
  GetCurrentPage = function() return page end,
}

bmd = {
  wait = function() end,
  scriptapp = function()
    if is("closed") and not read("started") then return nil end
    return resolve
  end,
}
