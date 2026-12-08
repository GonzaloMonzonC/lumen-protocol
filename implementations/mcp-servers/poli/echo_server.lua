dexec = require('util').exec
local net = require('net')
local http = require('http')
local json = require('json')

local port = 8082

local clients = {}
local client_count = 0

local function broadcast(message)
    for id, conn in pairs(clients) do
        if conn and conn.writable then
            conn:write(message .. '\n')
            conn:flush()
        end
    end
end

local function handleConnection(conn)
    client_count = client_count + 1
    local client_id = client_count
    clients[client_id] = conn

    conn:on('data', function(data)
        local message = data:read():gsub('\r\n', '')
        if message == 'ping' then
            conn:write('pong\n')
            conn:flush()
        elseif message == 'get_count' then
            conn:write(client_count .. '\n')
            conn:flush()
        else
            conn:write('unknown\n')
            conn:flush()
        end
    end)

    conn:on('close', function()
        clients[client_id] = nil
    end)
end

http.createServer(handleConnection):listen(port)

print('Mock MVM server escuchando en puerto ' .. port)
print('Clientes: ' .. client_count)